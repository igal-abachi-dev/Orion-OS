//! Language-model access. The gateway `llmd` owns the API keys and the only
//! network capability to the providers; clients see neither. Conversations use
//! a provider-neutral form, with provider-private blocks carried opaquely.
use alloc::{string::String, vec, vec::Vec};
use ostd::{Client, Error, Mem, Notif, Result};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// Registry classes of the `llm` service.
pub const CLASS_CHAT: u16 = 1;
pub const CLASS_SETTINGS: u16 = 2;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Provider {
    Claude,
    Codex,
}
impl Provider {
    pub const ALL: [Provider; 2] = [Provider::Claude, Provider::Codex];
    pub fn name(self) -> &'static str {
        match self {
            Provider::Claude => "Claude",
            Provider::Codex => "Codex",
        }
    }
}

#[derive(Serialize, Deserialize)]
pub enum Req {
    Status,
    /// Needs [`CLASS_SETTINGS`].
    Configure { provider: Provider, key: Option<String>, model: Option<String> },
    /// Attach [memory holding an encoded [`Prompt`], notification]. Replies
    /// with a stream number; the notification gets bit 2 as events arrive.
    Start { len: u32 },
    Poll { stream: u32 },
    Cancel { stream: u32 },
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ProviderStatus {
    pub provider: Provider,
    pub model: String,
    pub has_key: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Role {
    User,
    Assistant,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum Block {
    Text(String),
    /// `input` is a JSON object.
    ToolUse { id: String, name: String, input: String },
    ToolResult { id: String, content: String, is_error: bool },
    /// Anything else the provider returned (reasoning, for example), as raw
    /// JSON that must be sent back to the same provider unchanged.
    Opaque { provider: Provider, json: String },
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Msg {
    pub role: Role,
    pub blocks: Vec<Block>,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Tool {
    pub name: String,
    pub description: String,
    /// JSON schema of the input object.
    pub schema: String,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Prompt {
    pub provider: Provider,
    pub system: String,
    pub tools: Vec<Tool>,
    pub messages: Vec<Msg>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub enum Event {
    /// Visible text, as it is generated.
    Text(String),
    /// A short progress note or reasoning summary.
    Note(String),
    /// A finished block, to be appended to the conversation as is.
    Block(Block),
    Done { stop: Stop, input_tokens: u32, output_tokens: u32 },
    Failed(String),
}
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Stop {
    /// The answer is complete.
    End,
    /// The model wants its tool calls carried out.
    Tools,
    Length,
    Refused,
}

/// Encode a value into shared memory for transfers beyond the message limit.
pub fn to_mem<T: Serialize>(v: &T) -> Result<(Mem, u32)> {
    let b = postcard::to_allocvec(v).map_err(|_| Error::Protocol)?;
    let m = Mem::new(b.len() as u64)?;
    m.map()?.write(0, &b);
    Ok((m, b.len() as u32))
}
pub fn from_mem<T: DeserializeOwned>(m: &Mem, len: u32) -> Result<T> {
    let mut b = vec![0; (len as u64).min(m.size()) as usize];
    m.map_ro()?.read(0, &mut b);
    postcard::from_bytes(&b).map_err(|_| Error::Protocol)
}

pub struct Llm(pub Client);
impl Llm {
    pub fn status(&self) -> Result<Vec<ProviderStatus>> {
        self.0.call(&Req::Status)
    }
    pub fn configure(&self, provider: Provider, key: Option<String>, model: Option<String>) -> Result<()> {
        self.0.call(&Req::Configure { provider, key, model })
    }
    pub fn start(&self, p: &Prompt, wake: &Notif) -> Result<u32> {
        let (m, len) = to_mem(p)?;
        self.0.call_with(&Req::Start { len }, vec![m.0, wake.sender()?]).map(|r| r.0)
    }
    pub fn poll(&self, stream: u32) -> Result<Vec<Event>> {
        self.0.call(&Req::Poll { stream })
    }
    pub fn cancel(&self, stream: u32) {
        let _ = self.0.call::<_, ()>(&Req::Cancel { stream });
    }
}
