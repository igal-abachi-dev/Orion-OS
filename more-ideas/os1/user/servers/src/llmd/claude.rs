//! Anthropic Messages API: request encoding and stream decoding.
//!
//! The encoder is append-only by design: the same conversation always encodes
//! to the same prefix. That keeps prompt caching effective and keeps thinking
//! blocks, which are bound to the conversation they came from, valid.
use super::{Decoder, http::Base, quote};
use alloc::{borrow::ToOwned, format, string::String, vec::Vec};
use proto::llm::{Block, Event, Prompt, Provider, Role, Stop};
use serde_json::Value;

pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
pub const DEFAULT_BASE: &str = "https://api.anthropic.com";
const VERSION: &str = "2026-10-21";
/// Lets the service retry a declined request on another model by itself.
const BETA: &str = "server-side-fallback-2026-07-01";

pub fn request(base: &Base, key: &str, model: &str, p: &Prompt) -> Vec<u8> {
    let headers = [("x-api-key", key), ("anthropic-version", VERSION), ("anthropic-beta", BETA)];
    super::http::post(base, "/v1/messages", &headers, &body(model, p))
}

fn body(model: &str, p: &Prompt) -> String {
    let tools: Vec<String> = p
        .tools
        .iter()
        .map(|t| {
            let (n, d) = (quote(&t.name), quote(&t.description));
            format!(r#"{{"name":{n},"description":{d},"input_schema":{},"eager_input_streaming":true}}"#, t.schema)
        })
        .collect();
    let messages: Vec<String> = p
        .messages
        .iter()
        .map(|m| {
            let role = if m.role == Role::User { "user" } else { "assistant" };
            let blocks: Vec<String> = m.blocks.iter().filter_map(encode).collect();
            format!(r#"{{"role":"{role}","content":[{}]}}"#, blocks.join(","))
        })
        .collect();
    format!(
        concat!(
            r#"{{"model":{},"max_tokens":64000,"stream":true,"system":{},"cache_control":{{"type":"ephemeral"}},"#,
            r#""thinking":{{"type":"adaptive","display":"summarized"}},"output_config":{{"effort":"medium"}},"#,
            r#""fallbacks":"default","tools":[{}],"messages":[{}]}}"#
        ),
        quote(model),
        quote(&p.system),
        tools.join(","),
        messages.join(",")
    )
}

fn encode(b: &Block) -> Option<String> {
    Some(match b {
        Block::Text(t) => format!(r#"{{"type":"text","text":{}}}"#, quote(t)),
        Block::ToolUse { id, name, input } => {
            // Keep the model's own spelling of the arguments, unless it was
            // cut off or malformed, which the API would reject.
            let ok = serde_json::from_str::<Value>(input).is_ok_and(|v| v.is_object());
            let input = if ok { input.as_str() } else { "{}" };
            format!(r#"{{"type":"tool_use","id":{},"name":{},"input":{input}}}"#, quote(id), quote(name))
        }
        Block::ToolResult { id, content, is_error } => {
            let (id, c) = (quote(id), quote(content));
            format!(r#"{{"type":"tool_result","tool_use_id":{id},"content":{c},"is_error":{is_error}}}"#)
        }
        Block::Opaque { provider: Provider::Claude, json } => json.clone(),
        Block::Opaque { .. } => return None,
    })
}

/// Rebuilds the message from stream events.
#[derive(Default)]
pub struct Stream {
    blocks: Vec<(Value, String)>, // block, accumulated tool input
    input_tokens: u64,
    output_tokens: u64,
    stop: String,
}

impl Decoder for Stream {
    fn event(&mut self, data: &str, out: &mut Vec<Event>) {
        let Ok(mut v) = serde_json::from_str::<Value>(data) else { return };
        let kind = v["type"].as_str().unwrap_or("").to_owned();
        let index = v["index"].as_u64().unwrap_or(0) as usize;
        match kind.as_str() {
            "message_start" => {
                let u = &v["message"]["usage"];
                let n = |k: &str| u[k].as_u64().unwrap_or(0);
                self.input_tokens =
                    n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens");
            }
            "content_block_start" => self.blocks.push((v["content_block"].take(), String::new())),
            "content_block_delta" => {
                let Some((block, input)) = self.blocks.get_mut(index) else { return };
                let d = &v["delta"];
                let mut append = |field: &str| {
                    let add = d[field].as_str().unwrap_or("").to_owned();
                    let old = block[field].as_str().unwrap_or("").to_owned();
                    block[field] = Value::String(old + &add);
                    add
                };
                match d["type"].as_str() {
                    Some("text_delta") => out.push(Event::Text(append("text"))),
                    Some("thinking_delta") => out.push(Event::Note(append("thinking"))),
                    Some("signature_delta") => drop(append("signature")),
                    Some("input_json_delta") => input.push_str(d["partial_json"].as_str().unwrap_or("")),
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(s) = v["delta"]["stop_reason"].as_str() {
                    self.stop = s.into();
                }
                self.output_tokens = v["usage"]["output_tokens"].as_u64().unwrap_or(self.output_tokens);
            }
            "message_stop" => self.finish(out),
            "error" => {
                let m = v["error"]["message"].as_str().unwrap_or("The service reported an error.");
                out.push(Event::Failed(m.into()))
            }
            _ => {} // pings, and kinds invented after this was written
        }
    }
}

impl Stream {
    fn finish(&mut self, out: &mut Vec<Event>) {
        let is = |b: &Value, t: &str| b["type"] == t;
        // If another model took over part-way, everything but text from before
        // the switch must not be sent back.
        let switch = self.blocks.iter().rposition(|(b, _)| is(b, "fallback"));
        for (i, (b, input)) in core::mem::take(&mut self.blocks).into_iter().enumerate() {
            let stale = switch.is_some_and(|s| i < s);
            let text = |k: &str| b[k].as_str().unwrap_or("").to_owned();
            if is(&b, "text") {
                if !text("text").is_empty() {
                    out.push(Event::Block(Block::Text(text("text"))));
                }
            } else if stale {
            } else if is(&b, "tool_use") {
                let input = if input.trim().is_empty() { "{}".into() } else { input };
                out.push(Event::Block(Block::ToolUse { id: text("id"), name: text("name"), input }));
            } else {
                out.push(Event::Block(Block::Opaque { provider: Provider::Claude, json: format!("{b}") }));
            }
        }
        let stop = match self.stop.as_str() {
            "tool_use" => Stop::Tools,
            "max_tokens" | "model_context_window_exceeded" => Stop::Length,
            "refusal" => Stop::Refused,
            _ => Stop::End,
        };
        out.push(Event::Done {
            stop,
            input_tokens: self.input_tokens as u32,
            output_tokens: self.output_tokens as u32,
        });
    }
}

/// Human-readable message from an error response.
pub fn error(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    Some(v["error"]["message"].as_str()?.into())
}
