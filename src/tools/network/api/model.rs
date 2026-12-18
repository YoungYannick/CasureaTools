use serde::{Deserialize, Serialize};

pub const SCHEMA: u32 = 2;
pub const MIB: u64 = 1024 * 1024;
pub const PREVIEW_LIMIT: usize = MIB as usize;

pub fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApiError {
    pub code: String,
    pub field: String,
    pub detail: String,
}

impl ApiError {
    pub fn new(code: &str, field: &str, detail: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            field: field.into(),
            detail: detail.into(),
        }
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.field, self.detail)
    }
}

impl std::error::Error for ApiError {}
pub type Result<T> = std::result::Result<T, ApiError>;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Pair {
    pub enabled: bool,
    pub name: String,
    pub value: String,
    pub has_equals: bool,
    pub file: Option<String>,
}

impl Default for Pair {
    fn default() -> Self {
        Self {
            enabled: true,
            name: String::new(),
            value: String::new(),
            has_equals: true,
            file: None,
        }
    }
}

impl Pair {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Body {
    #[default]
    None,
    Raw {
        text: String,
    },
    Form {
        fields: Vec<Pair>,
    },
    Multipart {
        fields: Vec<Pair>,
    },
    Binary {
        file: Option<String>,
    },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Auth {
    #[default]
    None,
    Basic {
        username: String,
        password: String,
    },
    Bearer {
        token: String,
    },
    ApiKey {
        name: String,
        value: String,
        query: bool,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    pub timeout_ms: u64,
    pub request_limit: u64,
    pub response_limit: u64,
    pub auto_codec: bool,
    pub decompress: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            timeout_ms: 60_000,
            request_limit: 50 * MIB,
            response_limit: 50 * MIB,
            auto_codec: true,
            decompress: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Request {
    pub name: String,
    pub method: String,
    pub url: String,
    pub query: Vec<Pair>,
    pub headers: Vec<Pair>,
    pub body: Body,
    pub auth: Auth,
    pub settings: Settings,
}

impl Default for Request {
    fn default() -> Self {
        Self {
            name: String::new(),
            method: "GET".into(),
            url: String::new(),
            query: Vec::new(),
            headers: default_headers(),
            body: Body::None,
            auth: Auth::None,
            settings: Settings::default(),
        }
    }
}

pub fn default_headers() -> Vec<Pair> {
    vec![
        Pair::new(
            "User-Agent",
            format!("CasureaTools/{}", env!("CARGO_PKG_VERSION")),
        ),
        Pair::new("Accept", "*/*"),
        Pair::new("Accept-Encoding", "gzip, deflate"),
    ]
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Folder {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedRequest {
    pub id: String,
    pub folder_id: Option<String>,
    pub request: Request,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectiveHeader {
    pub name: String,
    pub value: String,
    pub sensitive: bool,
}

#[derive(Clone, Debug)]
pub struct Prepared {
    pub method: String,
    pub url: String,
    pub headers: Vec<EffectiveHeader>,
    pub body: Vec<u8>,
    pub settings: Settings,
}

#[derive(Clone, Debug, Default)]
pub struct Response {
    pub status: u16,
    pub version: String,
    pub elapsed_ms: u64,
    pub received_bytes: u64,
    pub decoded_bytes: Option<u64>,
    pub headers: Vec<Pair>,
    pub body: Vec<u8>,
    pub complete: bool,
    pub error: Option<ApiError>,
}

#[derive(Clone, Debug)]
pub struct Tab {
    pub id: String,
    pub request_id: Option<String>,
    pub folder_id: Option<String>,
    pub draft: Request,
    pub response: Option<Response>,
    pub request_view: i32,
    pub response_view: i32,
    pub scroll: f32,
    pub response_scroll: f32,
}

impl Default for Tab {
    fn default() -> Self {
        Self {
            id: id(),
            request_id: None,
            folder_id: None,
            draft: Request::default(),
            response: None,
            request_view: 0,
            response_view: 0,
            scroll: 0.0,
            response_scroll: 0.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    pub schema: u32,
    pub folders: Vec<Folder>,
    pub requests: Vec<SavedRequest>,
    #[serde(skip)]
    pub tabs: Vec<Tab>,
    #[serde(skip)]
    pub active_tab: String,
}

impl Default for Workspace {
    fn default() -> Self {
        let tab = Tab::default();
        Self {
            schema: SCHEMA,
            folders: Vec::new(),
            requests: Vec::new(),
            active_tab: tab.id.clone(),
            tabs: vec![tab],
        }
    }
}
