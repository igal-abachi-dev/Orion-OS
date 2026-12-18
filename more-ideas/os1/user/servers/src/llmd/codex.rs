//! OpenAI Responses API, used stateless: nothing is stored on their side, and
//! reasoning items travel back and forth in encrypted form.
use super::{Decoder, http::Base, quote};
use alloc::{borrow::ToOwned, format, string::String, vec::Vec};
use proto::llm::{Block, Event, Prompt, Provider, Role, Stop};
use serde_json::Value;

pub const DEFAULT_MODEL: &str = "gpt-6.2-sol";
pub const DEFAULT_BASE: &str = "https://api.openai.com";

pub fn request(base: &Base, key: &str, model: &str, p: &Prompt) -> Vec<u8> {
    let auth = format!("Bearer {key}");
    super::http::post(base, "/v1/responses", &[("Authorization", &auth)], &body(model, p))
}

fn body(model: &str, p: &Prompt) -> String {
    let tools: Vec<String> = p
        .tools
        .iter()
        .map(|t| {
            let (n, d) = (quote(&t.name), quote(&t.description));
            format!(r#"{{"type":"function","name":{n},"description":{d},"parameters":{},"strict":false}}"#, t.schema)
        })
        .collect();
    let items: Vec<String> =
        p.messages.iter().flat_map(|m| m.blocks.iter().filter_map(|b| encode(m.role, b))).collect();
    format!(
        concat!(
            r#"{{"model":{},"stream":true,"store":false,"instructions":{},"include":["reasoning.encrypted_content"],"#,
            r#""reasoning":{{"effort":"medium","summary":"auto"}},"tools":[{}],"input":[{}]}}"#
        ),
        quote(model),
        quote(&p.system),
        tools.join(","),
        items.join(",")
    )
}

fn encode(role: Role, b: &Block) -> Option<String> {
    Some(match b {
        Block::Text(t) => {
            let (role, kind) = if role == Role::User { ("user", "input_text") } else { ("assistant", "output_text") };
            format!(r#"{{"role":"{role}","content":[{{"type":"{kind}","text":{}}}]}}"#, quote(t))
        }
        Block::ToolUse { id, name, input } => {
            let (id, n, a) = (quote(id), quote(name), quote(input));
            format!(r#"{{"type":"function_call","call_id":{id},"name":{n},"arguments":{a}}}"#)
        }
        Block::ToolResult { id, content, is_error } => {
            let text = if *is_error { format!("Error: {content}") } else { content.clone() };
            format!(r#"{{"type":"function_call_output","call_id":{},"output":{}}}"#, quote(id), quote(&text))
        }
        Block::Opaque { provider: Provider::Codex, json } => json.clone(),
        Block::Opaque { .. } => return None,
    })
}

#[derive(Default)]
pub struct Stream {
    called: bool,
}

impl Decoder for Stream {
    fn event(&mut self, data: &str, out: &mut Vec<Event>) {
        let Ok(mut v) = serde_json::from_str::<Value>(data) else { return };
        let kind = v["type"].as_str().unwrap_or("").to_owned();
        let delta = |v: &Value| v["delta"].as_str().unwrap_or("").to_owned();
        match kind.as_str() {
            "response.output_text.delta" => out.push(Event::Text(delta(&v))),
            "response.reasoning_summary_text.delta" => out.push(Event::Note(delta(&v))),
            "response.output_item.done" => self.item(v["item"].take(), out),
            "response.completed" | "response.incomplete" => {
                let u = &v["response"]["usage"];
                let n = |k: &str| u[k].as_u64().unwrap_or(0) as u32;
                let reason = v["response"]["incomplete_details"]["reason"].as_str();
                let stop = match (kind.as_str(), reason) {
                    ("response.completed", _) if self.called => Stop::Tools,
                    ("response.completed", _) => Stop::End,
                    (_, Some("content_filter")) => Stop::Refused,
                    _ => Stop::Length,
                };
                out.push(Event::Done { stop, input_tokens: n("input_tokens"), output_tokens: n("output_tokens") });
            }
            "response.failed" => {
                let m = v["response"]["error"]["message"].as_str().unwrap_or("The request failed.");
                out.push(Event::Failed(m.into()))
            }
            "error" => {
                let m = v["message"].as_str().or(v["error"]["message"].as_str());
                out.push(Event::Failed(m.unwrap_or("The service reported an error.").into()))
            }
            _ => {}
        }
    }
}

impl Stream {
    fn item(&mut self, mut item: Value, out: &mut Vec<Event>) {
        let text = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_owned();
        match item["type"].as_str() {
            Some("message") => {
                let parts = item["content"].as_array().into_iter().flatten();
                let t: String = parts.filter_map(|p| p["text"].as_str().or(p["refusal"].as_str())).collect();
                if !t.is_empty() {
                    out.push(Event::Block(Block::Text(t)));
                }
            }
            Some("function_call") => {
                self.called = true;
                let (id, name, input) = (text(&item, "call_id"), text(&item, "name"), text(&item, "arguments"));
                out.push(Event::Block(Block::ToolUse { id, name, input }));
            }
            Some("reasoning") => {
                // Nothing is stored remotely, so the item's id means nothing.
                if let Some(o) = item.as_object_mut() {
                    o.remove("id");
                    o.remove("status");
                }
                out.push(Event::Block(Block::Opaque { provider: Provider::Codex, json: format!("{item}") }));
            }
            _ => {}
        }
    }
}

pub fn error(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    Some(v["error"]["message"].as_str()?.into())
}
