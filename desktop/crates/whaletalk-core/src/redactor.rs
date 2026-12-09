//! Credential filtering, in the same order as Android's `SecretRedactor.kt`.

use regex::{Captures, Regex};
use std::sync::OnceLock;

struct Patterns {
    osc: Regex,
    csi: Regex,
    qr: Regex,
    qq_url: Regex,
    initial: Regex,
    auth_header: Regex,
    key_header: Regex,
    bearer: Regex,
    basic: Regex,
    labeled: Regex,
    known: Regex,
}

fn patterns() -> &'static Patterns {
    static PATTERNS: OnceLock<Patterns> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        let re = |pattern| Regex::new(pattern).expect("static redaction expression");
        Patterns {
            osc: re(r"(?:\x1b\]|\x{009d})[^\x07\x1b\x{009c}]*(?:\x07|\x1b\\|\x{009c})"),
            csi: re(r"(?:\x1b\[|\x{009b})[0-?]*[ -/]*[@-~]"),
            qr: re(r"(?m)^[ \t\x{2580}-\x{259f}]{6,}\r?$"),
            qq_url: re(r#"(?i)https?://txz\.qq\.com/p\?[^\s\"'<>]+"#),
            initial: re(r"(?i)((?:Initial password|WebUi Token):\s*)\S+"),
            auth_header: re(r"(?im)^(\s*Authorization\s*:\s*)[^\r\n]+"),
            key_header: re(r"(?im)^([ \t]*(?:x-)?api[-_]?key[ \t]*:[ \t]*)[^\r\n]+"),
            bearer: re(r"(?i)(Bearer\s+)[A-Za-z0-9._~+/=-]+"),
            basic: re(r"(?i)(Basic\s+)[A-Za-z0-9+/=._~-]+"),
            labeled: re(concat!(
                r#"(?i)([?&](?:api_?key|access_token|token|key|secret)=)([^&\s"'<>]*)|"#,
                r#"(["']?(?:password|passwd|token|access_token|api_key|apikey|secret|authorization)["']?\s*[:=]\s*)(?:"[^"]*"|'[^']*'|[^\s,;}]+)"#
            )),
            known: re(r"\b(?:sk-[A-Za-z0-9_-]{12,}|AIza[0-9A-Za-z_-]{20,}|gh[pousr]_[A-Za-z0-9_]{20,}|github_pat_[A-Za-z0-9_]{20,})\b"),
        }
    })
}

/// Stateless facade suitable for use before persisting or publishing process logs.
pub struct SecretRedactor;

impl SecretRedactor {
    pub fn redact(text: &str) -> String {
        redact(text)
    }
}

pub fn redact(text: &str) -> String {
    let p = patterns();
    let text = p.osc.replace_all(text, "");
    let mut result = p.csi.replace_all(&text, "").into_owned();
    result = p.qr.replace_all(&result, "[登录二维码已隐藏]").into_owned();
    result = p
        .qq_url
        .replace_all(&result, "[登录二维码链接已隐藏]")
        .into_owned();
    for expression in [
        &p.initial,
        &p.auth_header,
        &p.key_header,
        &p.bearer,
        &p.basic,
    ] {
        result = expression
            .replace_all(&result, |c: &Captures<'_>| format!("{}[已隐藏]", &c[1]))
            .into_owned();
    }
    result = p
        .labeled
        .replace_all(&result, |c: &Captures<'_>| {
            if let Some(label) = c.get(3) {
                format!("{}[已隐藏]", label.as_str())
            } else if c.get(2).is_some_and(|v| !v.as_str().is_empty()) {
                format!("{}[已隐藏]", &c[1])
            } else {
                c[0].to_owned()
            }
        })
        .into_owned();
    p.known.replace_all(&result, "[已隐藏]").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_ordinary_text_and_brackets() {
        assert_eq!(
            redact("[INFO] 鲸语 ready (6199)"),
            "[INFO] 鲸语 ready (6199)"
        );
    }

    #[test]
    fn strips_terminal_formatting_before_credentials() {
        assert_eq!(redact("\x1b[31mpassword\x1b[0m: abc"), "password: [已隐藏]");
        assert_eq!(redact("\x1b]0;secret title\x07ready"), "ready");
        assert_eq!(redact("\u{009b}31mready\u{009d}title\u{009c}"), "ready");
    }

    #[test]
    fn removes_qr_links_and_terminal_art() {
        assert_eq!(
            redact("https://txz.qq.com/p?a=one&b=two"),
            "[登录二维码链接已隐藏]"
        );
        assert_eq!(redact("  ▄▀██  \nready"), "[登录二维码已隐藏]\nready");
    }

    #[test]
    fn hides_initial_password_and_webui_token() {
        assert_eq!(
            redact("Initial password: abc\nWebUi Token: def"),
            "Initial password: [已隐藏]\nWebUi Token: [已隐藏]"
        );
    }

    #[test]
    fn hides_entire_auth_and_key_headers() {
        assert_eq!(
            redact("Authorization: Custom secret words\nX-API-Key: opaque key"),
            "Authorization: [已隐藏]\nX-API-Key: [已隐藏]"
        );
    }

    #[test]
    fn hides_embedded_bearer_and_basic_values() {
        assert_eq!(
            redact("request Bearer abc.def== then Basic YTpi=="),
            "request Bearer [已隐藏] then Basic [已隐藏]"
        );
    }

    #[test]
    fn hides_quoted_and_unquoted_labels() {
        assert_eq!(
            redact(r#"{"password": "a b", 'secret': 's', token=x}"#),
            r#"{"password": [已隐藏], 'secret': [已隐藏], token=[已隐藏]}"#
        );
    }

    #[test]
    fn query_parameters_do_not_consume_following_parameters() {
        assert_eq!(
            redact("https://a/?token=abc&key=&limit=3&api_key=xyz"),
            "https://a/?token=[已隐藏]&key=&limit=3&api_key=[已隐藏]"
        );
    }

    #[test]
    fn hides_known_provider_credentials() {
        for secret in [
            "sk-abcdefghijkl",
            "AIza01234567890123456789",
            "ghp_abcdefghijklmnopqrst",
            "github_pat_abcdefghijklmnopqrst",
        ] {
            assert_eq!(redact(secret), "[已隐藏]");
        }
        assert_eq!(redact("sk-short"), "sk-short");
    }

    #[test]
    fn repeated_redaction_is_stable() {
        let once = redact("token=abc& password='long secret'");
        assert_eq!(redact(&once), once);
    }
}
