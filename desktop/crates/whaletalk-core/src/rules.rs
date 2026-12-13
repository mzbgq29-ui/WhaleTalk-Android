//! Input validation and local QQ reply-rule evaluation shared with Android.

use crate::{CoreError, Result};
use regex::Regex;
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashSet;
use std::fmt;
use std::sync::OnceLock;
use url::Url;

fn id_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[1-9][0-9]{4,19}$").expect("static QQ pattern"))
}

fn text_length(value: &str) -> usize {
    value.encode_utf16().count()
}

fn iso_control(ch: char) -> bool {
    matches!(ch, '\u{0000}'..='\u{001f}' | '\u{007f}'..='\u{009f}')
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BigFishResourceMode {
    Light,
    #[default]
    Balanced,
    Long,
}

impl BigFishResourceMode {
    pub fn title(self) -> &'static str {
        match self {
            Self::Light => "省资源",
            Self::Balanced => "均衡",
            Self::Long => "长对话",
        }
    }

    pub fn limits(self) -> ResourceLimits {
        match self {
            Self::Light => ResourceLimits {
                turns: 8,
                reply_tokens: 768,
                tool_steps: 4,
                replies_per_minute: 6,
            },
            Self::Balanced => ResourceLimits {
                turns: 16,
                reply_tokens: 1536,
                tool_steps: 8,
                replies_per_minute: 12,
            },
            Self::Long => ResourceLimits {
                turns: 24,
                reply_tokens: 3072,
                tool_steps: 12,
                replies_per_minute: 20,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceLimits {
    pub turns: u32,
    pub reply_tokens: u32,
    pub tool_steps: u32,
    pub replies_per_minute: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BigFishOptions {
    pub mode: BigFishResourceMode,
    pub wake_word: String,
    pub friend_needs_wake: bool,
    pub group_mention_only: bool,
    pub reply_with_quote: bool,
    pub reply_with_mention: bool,
    pub vision: bool,
    /// Android stores this switch in CompanionSettings rather than BigFishOptions.
    /// It controls both provider_settings.identifier and group_name_display.
    pub group_member_identity: bool,
}

impl Default for BigFishOptions {
    fn default() -> Self {
        Self {
            mode: BigFishResourceMode::Balanced,
            wake_word: "鲸语".into(),
            friend_needs_wake: false,
            group_mention_only: false,
            reply_with_quote: false,
            reply_with_mention: false,
            vision: false,
            group_member_identity: true,
        }
    }
}

impl BigFishOptions {
    pub fn validate(&self) -> Result<()> {
        static RE: OnceLock<Regex> = OnceLock::new();
        let re =
            RE.get_or_init(|| Regex::new(r"^[\p{L}\p{N}_-]{1,16}$").expect("static wake pattern"));
        if !re.is_match(&self.wake_word) {
            return Err(CoreError::Invalid(
                "唤醒词需为 1–16 个文字、数字、下划线或短横线".into(),
            ));
        }
        Ok(())
    }

    pub fn from_json(value: &str) -> Result<Self> {
        let options: Self = serde_json::from_str(value)?;
        options.validate()?;
        Ok(options)
    }

    /// Generate the two Android provider switches together, preventing a mixed state.
    pub fn group_identity_settings(&self) -> serde_json::Value {
        serde_json::json!({
            "identifier": self.group_member_identity,
            "group_name_display": self.group_member_identity,
        })
    }
}

/// Header pairs preserve order and allow validation before duplicates can be overwritten.
pub type CustomHeaders = Vec<(String, String)>;

#[derive(Clone)]
pub struct BigFishSetup {
    pub owner: String,
    pub endpoint: String,
    pub model: String,
    pub key: String,
    pub friends: String,
    pub groups: String,
    pub options: BigFishOptions,
    pub custom_headers: CustomHeaders,
}

impl fmt::Debug for BigFishSetup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BigFishSetup([private])")
    }
}

/// Credentials deliberately have no automatic Debug or Serialize implementation.
#[derive(Clone)]
pub struct BigFishInput {
    pub owner: String,
    pub endpoint: String,
    pub model: String,
    pub key: String,
    pub friends: Vec<String>,
    pub groups: Vec<String>,
    pub options: BigFishOptions,
    pub custom_headers: CustomHeaders,
}

impl fmt::Debug for BigFishInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BigFishInput([private])")
    }
}

impl BigFishInput {
    pub fn new(raw: BigFishSetup) -> Result<Self> {
        let owner = raw.owner.trim().to_owned();
        if !owner.is_empty() && !id_pattern().is_match(&owner) {
            return Err(CoreError::Invalid(
                "请填写主人的 QQ 号，不是机器人的小号".into(),
            ));
        }
        let endpoint = Self::normalize_endpoint(&raw.endpoint)?;
        if raw.model.chars().any(iso_control) {
            return Err(CoreError::Invalid("请填写有效的模型名称".into()));
        }
        let model = raw.model.trim().to_owned();
        if !(1..=160).contains(&text_length(&model)) {
            return Err(CoreError::Invalid("请填写有效的模型名称".into()));
        }
        let key = raw.key.trim().to_owned();
        if !(8..=8192).contains(&text_length(&key))
            || key.chars().any(|ch| ch.is_whitespace() || iso_control(ch))
        {
            return Err(CoreError::Invalid("请填写完整的 API Key".into()));
        }
        let mut friends = Self::parse_ids(&raw.friends)?;
        if !owner.is_empty() && !friends.contains(&owner) {
            friends.push(owner.clone());
        }
        let groups = Self::parse_ids(&raw.groups)?;
        raw.options.validate()?;
        let custom_headers = Self::normalize_headers(&raw.custom_headers)?;
        Ok(Self {
            owner,
            endpoint,
            model,
            key,
            friends,
            groups,
            options: raw.options,
            custom_headers,
        })
    }

    pub fn normalize_endpoint(raw: &str) -> Result<String> {
        // Keep Android's exact removeSuffix ordering and preserve the user's base spelling.
        let trimmed = raw.trim();
        let text = trimmed.strip_suffix('/').unwrap_or(trimmed);
        let text = text.strip_suffix("/chat/completions").unwrap_or(text);
        let invalid =
            || CoreError::Invalid("接口地址须为 HTTPS，不能带密钥、查询参数或账号密码".into());
        if text_length(text) > 1000
            || text.chars().any(|ch| ch.is_whitespace() || iso_control(ch))
            || text.contains('\\')
            || !text.starts_with("https://")
        {
            return Err(invalid());
        }
        // URL parsers accept malformed percent escapes; java.net.URI does not.
        let bytes = text.as_bytes();
        for (index, byte) in bytes.iter().enumerate() {
            if *byte == b'%'
                && (index + 2 >= bytes.len()
                    || !bytes[index + 1..=index + 2]
                        .iter()
                        .all(u8::is_ascii_hexdigit))
            {
                return Err(invalid());
            }
        }
        let authority = text[8..].split('/').next().unwrap_or_default();
        if authority.is_empty() || text.contains(['"', '<', '>', '{', '}', '|', '^', '`']) {
            return Err(invalid());
        }
        let url = Url::parse(text).map_err(|_| invalid())?;
        if url.scheme() != "https"
            || url.host_str().is_none_or(str::is_empty)
            || !url.username().is_empty()
            || url.password().is_some()
            || authority.contains('@')
            || url.query().is_some()
            || url.fragment().is_some()
            || url.port() == Some(0)
            || !authority.is_ascii()
        {
            return Err(invalid());
        }
        Ok(text.to_owned())
    }

    pub fn parse_ids(raw: &str) -> Result<Vec<String>> {
        if text_length(raw) > 4096 {
            return Err(CoreError::Invalid("QQ 号或群号列表过长".into()));
        }
        let mut values = Vec::new();
        let mut seen = HashSet::new();
        for value in raw
            .split(|ch: char| ch.is_whitespace() || matches!(ch, ',' | '，' | ';' | '；'))
            .filter(|v| !v.is_empty())
        {
            if !id_pattern().is_match(value) {
                return Err(CoreError::Invalid(
                    "QQ 号或群号格式不正确，请用逗号分隔".into(),
                ));
            }
            if seen.insert(value) {
                values.push(value.to_owned());
            }
        }
        if values.len() > 100 {
            return Err(CoreError::Invalid(
                "QQ 号或群号格式不正确，请用逗号分隔".into(),
            ));
        }
        Ok(values)
    }

    pub fn normalize_headers(headers: &[(String, String)]) -> Result<CustomHeaders> {
        static RE: OnceLock<Regex> = OnceLock::new();
        let pattern = RE.get_or_init(|| {
            Regex::new(r"^[!#$%&'*+\-.^_`|~0-9A-Za-z]{1,128}$").expect("static header name pattern")
        });
        if headers.len() > 20 {
            return Err(CoreError::Invalid("自定义请求头最多填写 20 项".into()));
        }
        let mut result = Vec::new();
        let mut seen = HashSet::new();
        for (raw_name, raw_value) in headers {
            let name = raw_name.trim();
            let value = raw_value.trim();
            if !pattern.is_match(name) {
                return Err(CoreError::Invalid("自定义请求头名称格式不正确".into()));
            }
            let lower = name.to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "authorization"
                    | "host"
                    | "content-length"
                    | "content-type"
                    | "transfer-encoding"
                    | "connection"
                    | "proxy-authorization"
            ) {
                return Err(CoreError::Invalid(format!(
                    "请勿在自定义请求头中覆盖 {name}"
                )));
            }
            if !seen.insert(lower) {
                return Err(CoreError::Invalid(format!(
                    "自定义请求头存在重复项：{name}"
                )));
            }
            if !(1..=2048).contains(&text_length(value)) || value.chars().any(iso_control) {
                return Err(CoreError::Invalid(format!(
                    "自定义请求头 {name} 的值不能为空或包含非法字符"
                )));
            }
            result.push((name.to_owned(), value.to_owned()));
        }
        Ok(result)
    }

    pub fn parse_headers(raw: &str) -> Result<CustomHeaders> {
        if text_length(raw) > 16384 {
            return Err(CoreError::Invalid("自定义请求头内容过长".into()));
        }
        let text = raw.trim();
        if text.is_empty() {
            return Ok(Vec::new());
        }
        let entries = if text.starts_with('{') {
            let mut deserializer = serde_json::Deserializer::from_str(text);
            let entries = HeaderEntries::deserialize(&mut deserializer)?.0;
            deserializer.end()?;
            entries
        } else {
            let mut entries = Vec::new();
            for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
                let Some((name, value)) = line.split_once(':').filter(|(name, _)| !name.is_empty())
                else {
                    return Err(CoreError::Invalid(
                        "自定义请求头每行请按 Name: Value 格式填写，或填写 JSON 对象".into(),
                    ));
                };
                entries.push((name.to_owned(), value.to_owned()));
            }
            entries
        };
        Self::normalize_headers(&entries)
    }

    pub fn format_headers(headers: &[(String, String)]) -> String {
        headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}"))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

struct HeaderEntries(CustomHeaders);

impl<'de> Deserialize<'de> for HeaderEntries {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct HeaderVisitor;
        impl<'de> Visitor<'de> for HeaderVisitor {
            type Value = HeaderEntries;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object of string header names and string values")
            }

            fn visit_map<M: MapAccess<'de>>(
                self,
                mut map: M,
            ) -> std::result::Result<Self::Value, M::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry::<String, String>()? {
                    entries.push(entry);
                }
                Ok(HeaderEntries(entries))
            }
        }
        deserializer.deserialize_map(HeaderVisitor)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReplyRuleResult {
    Allowed,
    NotAllowed,
    NotAwakened,
}

pub struct ReplyRulePreview;

pub struct ReplyRuleInput<'a> {
    pub owner: &'a str,
    pub friends: &'a str,
    pub groups: &'a str,
    pub options: &'a BigFishOptions,
    pub recipient: &'a str,
    pub group: bool,
    pub mentions_bot: bool,
    pub message: &'a str,
}

impl ReplyRulePreview {
    pub fn wake_prefixes(options: &BigFishOptions) -> Vec<&str> {
        if options.group_mention_only {
            vec!["/"]
        } else {
            vec![&options.wake_word, "/"]
        }
    }

    pub fn evaluate(input: ReplyRuleInput<'_>) -> Result<ReplyRuleResult> {
        input.options.validate()?;
        if !id_pattern().is_match(input.recipient) {
            return Err(CoreError::Invalid(
                "试算对象须为单个有效 QQ 号或群号".into(),
            ));
        }
        let allowed = if input.group {
            BigFishInput::parse_ids(input.groups)?
                .iter()
                .any(|id| id == input.recipient)
        } else {
            input.recipient == input.owner.trim()
                || BigFishInput::parse_ids(input.friends)?
                    .iter()
                    .any(|id| id == input.recipient)
        };
        if !allowed {
            return Ok(ReplyRuleResult::NotAllowed);
        }
        let awakened = (!input.group && !input.options.friend_needs_wake)
            || input.mentions_bot
            || Self::wake_prefixes(input.options)
                .iter()
                .any(|prefix| input.message.trim_start().starts_with(prefix));
        Ok(if awakened {
            ReplyRuleResult::Allowed
        } else {
            ReplyRuleResult::NotAwakened
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BigFishModelPreset {
    pub title: &'static str,
    pub endpoint: &'static str,
    pub model: &'static str,
}

pub const MODEL_PRESETS: [BigFishModelPreset; 5] = [
    BigFishModelPreset {
        title: "DeepSeek",
        endpoint: "https://api.deepseek.com/v1",
        model: "deepseek-chat",
    },
    BigFishModelPreset {
        title: "百炼",
        endpoint: "https://dashscope.aliyuncs.com/compatible-mode/v1",
        model: "qwen-plus",
    },
    BigFishModelPreset {
        title: "硅基流动",
        endpoint: "https://api.siliconflow.cn/v1",
        model: "deepseek-ai/DeepSeek-V3.2",
    },
    BigFishModelPreset {
        title: "智谱",
        endpoint: "https://open.bigmodel.cn/api/paas/v4",
        model: "glm-4-flash",
    },
    BigFishModelPreset {
        title: "OpenAI",
        endpoint: "https://api.openai.com/v1",
        model: "gpt-4.1-mini",
    },
];

pub fn completion_token_limit(model: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(o[1-9](?:[.-].*)?|gpt-(?:[5-9]|[1-9][0-9])(?:[.-].*)?)$")
            .expect("static model pattern")
    })
    .is_match(model.rsplit('/').next().unwrap_or(model))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> BigFishSetup {
        BigFishSetup {
            owner: "100001".into(),
            endpoint: "https://api.deepseek.com/v1".into(),
            model: "deepseek-chat".into(),
            key: "sk-test-value-not-real".into(),
            friends: String::new(),
            groups: String::new(),
            options: BigFishOptions::default(),
            custom_headers: Vec::new(),
        }
    }

    #[test]
    fn normalizes_setup_without_printing_secrets() {
        let input = BigFishInput::new(setup()).unwrap();
        assert_eq!(input.friends, ["100001"]);
        assert_eq!(format!("{input:?}"), "BigFishInput([private])");
        assert_eq!(format!("{:?}", setup()), "BigFishSetup([private])");
        assert_eq!(
            BigFishInput::normalize_endpoint(" https://api.deepseek.com/v1/chat/completions/ ")
                .unwrap(),
            input.endpoint
        );
    }

    #[test]
    fn rejects_insecure_credential_bearing_and_invalid_endpoints() {
        for endpoint in [
            "http://example.org/v1",
            "https://user:password@example.org",
            "https://@example.org",
            "https://example.org?key=hidden",
            "https://example.org/#key",
            "",
            "https:///oops",
            "https://example.org:0",
            "https://example.org:70000",
            "https://example.org/%oops",
            "https://example.org\\foo",
            "HTTPS://example.org",
        ] {
            assert!(
                BigFishInput::normalize_endpoint(endpoint).is_err(),
                "{endpoint}"
            );
        }
        assert!(BigFishInput::normalize_endpoint("https://[::1]:443/v1").is_ok());
    }

    #[test]
    fn rejects_invalid_owner_at_boundaries() {
        let mut local = setup();
        local.owner.clear();
        local.friends.clear();
        assert!(BigFishInput::new(local).unwrap().friends.is_empty());
        for owner in ["0", "1000", "012345", "abc", "123456789012345678901"] {
            let mut raw = setup();
            raw.owner = owner.into();
            assert!(BigFishInput::new(raw).is_err());
        }
    }

    #[test]
    fn rejects_secret_and_model_control_characters() {
        for key in [
            String::new(),
            "short".into(),
            "sk-key\r\nInjected: value".into(),
            "a".repeat(8193),
        ] {
            let mut raw = setup();
            raw.key = key;
            assert!(BigFishInput::new(raw).is_err());
        }
        for model in ["".into(), "hello\u{0085}".into(), "a".repeat(161)] {
            let mut raw = setup();
            raw.model = model;
            assert!(BigFishInput::new(raw).is_err());
        }
    }

    #[test]
    fn ids_deduplicate_preserving_order_without_dropping_invalid_values() {
        assert_eq!(
            BigFishInput::parse_ids("100002，100002\n100003;100004；100005").unwrap(),
            ["100002", "100003", "100004", "100005"]
        );
        assert!(BigFishInput::parse_ids("100001,bad").is_err());
        assert!(BigFishInput::parse_ids(
            &(100000..100101)
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(",")
        )
        .is_err());
        assert!(BigFishInput::parse_ids(&" ".repeat(4097)).is_err());
    }

    #[test]
    fn setup_always_allows_owner_and_keeps_groups_separate() {
        let mut raw = setup();
        raw.friends = "100002,100002".into();
        raw.groups = "200001;200002".into();
        let input = BigFishInput::new(raw).unwrap();
        assert_eq!(input.friends, ["100002", "100001"]);
        assert_eq!(input.groups, ["200001", "200002"]);
    }

    #[test]
    fn parses_and_round_trips_line_and_json_headers() {
        let lines = BigFishInput::parse_headers(
            "User-Agent: opencode/1.0\n\nx-opencode-session: sess:abc-123\n",
        )
        .unwrap();
        let json = BigFishInput::parse_headers(
            r#"{"User-Agent":"opencode/1.0","x-opencode-session":"sess:abc-123"}"#,
        )
        .unwrap();
        assert_eq!(lines, json);
        assert_eq!(
            BigFishInput::parse_headers(&BigFishInput::format_headers(&lines)).unwrap(),
            lines
        );
        assert!(BigFishInput::parse_headers("  ").unwrap().is_empty());
    }

    #[test]
    fn headers_reject_overrides_duplicates_and_non_string_json() {
        for raw in [
            "Authorization: Bearer evil",
            "Host: evil.example",
            "Content-Type: text/plain",
            "User-Agent: a\nuser-agent: b",
            "NoColonHere",
            "Bad Name: value",
            "X-Empty:   ",
            r#"{"X-Num":123}"#,
            r#"{"X-Value":"one","X-Value":"two"}"#,
            r#"{"X-A":"one","x-a":"two"}"#,
            r#"{"X-Broken":"unclosed}"#,
            r#"{"X-A":"one"} trailing"#,
        ] {
            assert!(BigFishInput::parse_headers(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn headers_reject_injection_and_excess_limits() {
        assert!(BigFishInput::normalize_headers(&[(
            "X-Inject".into(),
            "ok\r\nInjected: yes".into()
        )])
        .is_err());
        let raw = (1..22)
            .map(|i| format!("X-{i}: value"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(BigFishInput::parse_headers(&raw).is_err());
        assert!(BigFishInput::parse_headers(&"x".repeat(16385)).is_err());
    }

    #[test]
    fn validates_wake_words_and_defaults() {
        assert_eq!(
            BigFishOptions::default().mode,
            BigFishResourceMode::Balanced
        );
        for word in [
            "",
            "/reset",
            "hi\nthere",
            "a b",
            "abcdefghijklmnopq",
            "'\";",
        ] {
            let options = BigFishOptions {
                wake_word: word.into(),
                ..BigFishOptions::default()
            };
            assert!(options.validate().is_err());
        }
        assert!(BigFishOptions::from_json(r#"{"wakeWord":"小鲸鱼"}"#).is_ok());
        assert!(BigFishOptions::from_json(r#"{"wakeWord":"/reset"}"#).is_err());
    }

    #[test]
    fn resource_modes_increase_together() {
        let modes = [
            BigFishResourceMode::Light,
            BigFishResourceMode::Balanced,
            BigFishResourceMode::Long,
        ];
        for pair in modes.windows(2) {
            let a = pair[0].limits();
            let b = pair[1].limits();
            assert!(
                a.turns < b.turns && a.reply_tokens < b.reply_tokens && a.tool_steps < b.tool_steps
            );
        }
        assert_eq!(BigFishResourceMode::Long.limits().replies_per_minute, 20);
    }

    fn evaluate(
        recipient: &str,
        group: bool,
        message: &str,
        mentions: bool,
        options: &BigFishOptions,
    ) -> ReplyRuleResult {
        ReplyRulePreview::evaluate(ReplyRuleInput {
            owner: "100001",
            friends: "100002",
            groups: "200001",
            options,
            recipient,
            group,
            mentions_bot: mentions,
            message,
        })
        .unwrap()
    }

    #[test]
    fn unlisted_groups_cannot_wake_and_listed_groups_need_a_trigger() {
        let options = BigFishOptions::default();
        assert_eq!(
            evaluate("200005", true, "", true, &options),
            ReplyRuleResult::NotAllowed
        );
        assert_eq!(
            evaluate("200001", true, "你好", false, &options),
            ReplyRuleResult::NotAwakened
        );
        assert_eq!(
            evaluate("200001", true, "  鲸语你好", false, &options),
            ReplyRuleResult::Allowed
        );
    }

    #[test]
    fn mention_only_mode_still_allows_slash_and_mention() {
        let options = BigFishOptions {
            group_mention_only: true,
            ..BigFishOptions::default()
        };
        assert_eq!(
            evaluate("200001", true, "鲸语你好", false, &options),
            ReplyRuleResult::NotAwakened
        );
        assert_eq!(
            evaluate("200001", true, "", true, &options),
            ReplyRuleResult::Allowed
        );
        assert_eq!(
            evaluate("200001", true, "/帮助", false, &options),
            ReplyRuleResult::Allowed
        );
    }

    #[test]
    fn private_chats_respect_owner_whitelist_and_wake_option() {
        let options = BigFishOptions::default();
        assert_eq!(
            evaluate("100001", false, "", false, &options),
            ReplyRuleResult::Allowed
        );
        assert_eq!(
            evaluate("100002", false, "", false, &options),
            ReplyRuleResult::Allowed
        );
        assert_eq!(
            evaluate("100003", false, "", false, &options),
            ReplyRuleResult::NotAllowed
        );
        let options = BigFishOptions {
            friend_needs_wake: true,
            ..options
        };
        assert_eq!(
            evaluate("100001", false, "", false, &options),
            ReplyRuleResult::NotAwakened
        );
    }

    #[test]
    fn preview_validates_recipient_and_group_identity_has_no_wake_side_effect() {
        let options = BigFishOptions {
            group_member_identity: false,
            ..BigFishOptions::default()
        };
        assert_eq!(
            evaluate("200001", true, "鲸语你好", false, &options),
            ReplyRuleResult::Allowed
        );
        assert_eq!(
            options.group_identity_settings(),
            serde_json::json!({"identifier":false,"group_name_display":false})
        );
        assert!(ReplyRulePreview::evaluate(ReplyRuleInput {
            owner: "100001",
            friends: "",
            groups: "",
            options: &options,
            recipient: "100001,100002",
            group: false,
            mentions_bot: false,
            message: ""
        })
        .is_err());
    }

    #[test]
    fn shared_runtime_examples() {
        let rows = include_str!("../../../../core/src/test/resources/reply-rules.txt");
        assert!(rows.lines().count() > 1);
        for row in rows.lines().skip(1) {
            let field = row.split('\t').collect::<Vec<_>>();
            assert_eq!(field.len(), 7);
            let options = BigFishOptions {
                friend_needs_wake: field[3] == "1",
                group_mention_only: field[4] == "1",
                ..Default::default()
            };
            let actual = ReplyRulePreview::evaluate(ReplyRuleInput {
                owner: "100001",
                friends: "100002",
                groups: "200001",
                options: &options,
                recipient: field[0],
                group: field[1] == "1",
                mentions_bot: field[2] == "1",
                message: field[5],
            })
            .unwrap();
            assert_eq!(serde_json::to_value(actual).unwrap(), field[6], "{row}");
        }
    }

    #[test]
    fn preset_urls_and_modern_token_limit_match_android() {
        for preset in MODEL_PRESETS {
            assert_eq!(
                BigFishInput::normalize_endpoint(preset.endpoint).unwrap(),
                preset.endpoint
            );
        }
        for model in ["o3", "o4-mini", "gpt-5.1", "openai/gpt-5"] {
            assert!(completion_token_limit(model));
        }
        for model in ["gpt-4.1-mini", "deepseek-chat", "qwen-plus", "foo-gpt-5"] {
            assert!(!completion_token_limit(model));
        }
    }
}
