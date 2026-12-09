// SPDX-License-Identifier: MIT
//! Offline text-only V1/V2/V3 character-card adapter.
//!
//! Wire limits, PNG metadata precedence and persona output match Android's
//! `TavernCharacterCard.kt`. Only whitelisted text fields are converted; extension
//! scripts, remote assets and executable directives are never loaded or executed.

use crate::{CoreError, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use flate2::read::ZlibDecoder;
use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Read;
use std::sync::LazyLock;

pub const MAX_FILE: usize = 16 * 1024 * 1024;
pub const MAX_JSON: usize = 2 * 1024 * 1024;
const PNG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
static MACROS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\{\{\s*(char|user|original)\s*}}").expect("constant macro pattern")
});

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Persona {
    pub persona_id: String,
    pub system_prompt: String,
    pub begin_dialogs: Vec<String>,
}

fn invalid(message: &str) -> CoreError {
    CoreError::Invalid(message.to_owned())
}

/// Bound allocation even for compressed metadata or caller-supplied streams.
pub fn read_limited(input: impl Read, maximum: usize) -> Result<Vec<u8>> {
    let limit = u64::try_from(maximum)
        .map_err(|_| invalid("角色卡大小限制无效"))?
        .saturating_add(1);
    let mut bytes = Vec::new();
    input.take(limit).read_to_end(&mut bytes)?;
    if bytes.len() > maximum {
        return Err(invalid("角色卡文件超过大小限制"));
    }
    Ok(bytes)
}

fn json_object(bytes: &[u8]) -> Result<Value> {
    if bytes.len() > MAX_JSON {
        return Err(invalid("JSON 角色卡需在 2 MB 以内"));
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| invalid("文件不是有效角色卡，请使用原始 PNG 或 JSON 文件"))?;
    let value: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|_| invalid("文件不是有效角色卡，请使用原始 PNG 或 JSON 文件"))?;
    if !value.is_object() {
        return Err(invalid("角色卡 JSON 须为对象"));
    }
    Ok(value)
}

/// Decode JSON or PNG, validating CRCs on every PNG chunk through IEND.
/// `ccv3` metadata takes precedence over `chara`, regardless of chunk order.
pub fn decode(bytes: &[u8]) -> Result<Value> {
    if bytes.is_empty() || bytes.len() > MAX_FILE {
        return Err(invalid("角色卡文件需在 16 MB 以内"));
    }
    if !bytes.starts_with(PNG) {
        return json_object(bytes);
    }
    let mut position = PNG.len();
    let mut chara = None;
    let mut ccv3 = None;
    let mut ended = false;
    while position < bytes.len() {
        let header = bytes
            .get(position..position.saturating_add(8))
            .ok_or_else(|| invalid("PNG 角色卡不完整"))?;
        let length = u32::from_be_bytes(
            header[..4]
                .try_into()
                .map_err(|_| invalid("PNG 数据长度异常"))?,
        ) as usize;
        if length > MAX_FILE {
            return Err(invalid("PNG 数据长度异常"));
        }
        let end = position
            .checked_add(length)
            .and_then(|n| n.checked_add(12))
            .filter(|&n| n <= bytes.len())
            .ok_or_else(|| invalid("PNG 数据长度异常"))?;
        let kind = &header[4..8];
        let payload = &bytes[position + 8..end - 4];
        let expected = u32::from_be_bytes(
            bytes[end - 4..end]
                .try_into()
                .map_err(|_| invalid("PNG 数据长度异常"))?,
        );
        if crc32fast::hash(&bytes[position + 4..end - 4]) != expected {
            return Err(invalid("PNG 角色卡校验失败，文件可能已损坏"));
        }
        if matches!(kind, b"tEXt" | b"zTXt" | b"iTXt") {
            if let Some((key, value)) = metadata(kind, payload)? {
                if key == "ccv3" {
                    ccv3 = Some(value);
                } else {
                    chara = Some(value);
                }
            }
        }
        position = end;
        if kind == b"IEND" {
            if length != 0 {
                return Err(invalid("PNG 角色卡结尾无效"));
            }
            ended = true;
            break;
        }
    }
    if !ended {
        return Err(invalid("PNG 角色卡缺少结尾"));
    }
    ccv3.or(chara)
        .ok_or_else(|| invalid("这张 PNG 没有酒馆角色数据，请使用原始角色卡文件"))
}

fn metadata(kind: &[u8], payload: &[u8]) -> Result<Option<(&'static str, Value)>> {
    let Some(zero) = payload.iter().position(|&b| b == 0) else {
        return Ok(None);
    };
    let key = match &payload[..zero] {
        b"chara" => "chara",
        b"ccv3" => "ccv3",
        _ => return Ok(None),
    };
    let mut start = zero + 1;
    let mut compressed = false;
    if kind == b"zTXt" {
        if payload.get(start) != Some(&0) {
            return Err(invalid("PNG 压缩方式无效"));
        }
        start += 1;
        compressed = true;
    } else if kind == b"iTXt" {
        let fields = payload
            .get(start..start + 2)
            .ok_or_else(|| invalid("PNG 国际文本不完整"))?;
        if fields[0] > 1 || fields[1] != 0 {
            return Err(invalid("PNG 压缩方式无效"));
        }
        compressed = fields[0] == 1;
        start += 2;
        for _ in 0..2 {
            let offset = payload[start..]
                .iter()
                .position(|&b| b == 0)
                .ok_or_else(|| invalid("PNG 国际文本不完整"))?;
            start += offset + 1;
        }
    }
    let raw = &payload[start..];
    let text = if compressed {
        read_limited(ZlibDecoder::new(raw), MAX_JSON * 2)?
    } else {
        if raw.len() > MAX_JSON * 2 {
            return Err(invalid("PNG 角色卡文字过长"));
        }
        raw.to_vec()
    };
    let decoded = if std::str::from_utf8(&text).is_ok_and(|s| s.trim_start().starts_with('{')) {
        text
    } else {
        let encoded: Vec<u8> = text
            .into_iter()
            .filter(|b| !b.is_ascii_whitespace())
            .collect();
        STANDARD
            .decode(encoded)
            .map_err(|_| invalid("PNG 角色卡 Base64 无效"))?
    };
    Ok(Some((key, json_object(&decoded)?)))
}

pub fn data(value: &Value) -> &Value {
    value.get("data").filter(|v| v.is_object()).unwrap_or(value)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

/// Replace only the three static Android macros. Replacement values are literal.
pub fn render(source: &str, name: &str, user: &str) -> String {
    MACROS
        .replace_all(source, |captures: &Captures<'_>| {
            match captures[1].to_ascii_lowercase().as_str() {
                "char" => name,
                "user" => user,
                _ => "",
            }
        })
        .into_owned()
}

pub fn greeting(value: &Value, user: &str) -> String {
    let card = data(value);
    render(text(card, "first_mes"), text(card, "name"), user)
}

/// Produce precisely the persona keys consumed by AstrBot's persona API.
pub fn convert(value: &Value, user: &str) -> Result<Persona> {
    let card = data(value);
    let name = text(card, "name").trim();
    if !(1..=120).contains(&name.encode_utf16().count()) {
        return Err(invalid("角色卡缺少有效名称"));
    }
    let mut sections = vec![format!(
        "角色：{name}\n默认用中文自然交流，遵循下列角色设定；除非用户指定其他语言。"
    )];
    let mut substance = false;
    for (key, label) in [
        ("system_prompt", "角色指令"),
        ("description", "人物设定"),
        ("personality", "性格与说话风格"),
        ("scenario", "故事背景"),
        ("mes_example", "对话示例"),
        ("post_history_instructions", "回复补充"),
    ] {
        let source = text(card, key).trim();
        if !source.is_empty() {
            let source = if key == "mes_example" {
                source.replace("\\n", "\n")
            } else {
                source.to_owned()
            };
            sections.push(format!("{label}：\n{}", render(&source, name, user)));
            substance = true;
        }
    }
    let opening = greeting(value, user);
    if !opening.trim().is_empty() {
        sections.push(format!(
            "开场参考（只用于建立场景，不要每次回复重复）：\n{opening}"
        ));
    }
    let mut lore = Vec::new();
    if let Some(entries) = card
        .get("character_book")
        .and_then(|b| b.get("entries"))
        .and_then(Value::as_array)
    {
        if entries.len() > 1000 {
            return Err(invalid("世界书条目过多，请精简后导入"));
        }
        let mut active: Vec<&Value> = entries
            .iter()
            .filter(|entry| {
                entry.is_object()
                    && entry
                        .get("enabled")
                        .and_then(Value::as_bool)
                        .unwrap_or(true)
            })
            .collect();
        active.sort_by_key(|entry| {
            entry
                .get("insertion_order")
                .and_then(Value::as_i64)
                .unwrap_or(100)
        });
        for entry in active {
            let content = text(entry, "content").trim();
            if content.is_empty() {
                continue;
            }
            let keys: Vec<&str> = entry
                .get("keys")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .collect();
            let constant = entry
                .get("constant")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let condition = if constant || keys.is_empty() {
                "常驻设定".to_owned()
            } else {
                format!("仅在相关情境或关键词（{}）出现时参考", keys.join("、"))
            };
            lore.push(format!("{condition}：{}", render(content, name, user)));
        }
    }
    if !substance && opening.trim().is_empty() && lore.is_empty() {
        return Err(invalid("角色卡没有人物设定、开场或世界书"));
    }
    if !lore.is_empty() {
        sections.push(format!(
            "世界书参考（静态文字适配，不运行脚本）：\n{}",
            lore.join("\n\n")
        ));
    }
    let system_prompt = sections.join("\n\n");
    if system_prompt.encode_utf16().count() > 65536 {
        return Err(invalid("角色卡文字超过 64K，请精简设定或世界书后导入"));
    }
    let begin_dialogs = if opening.trim().is_empty() {
        Vec::new()
    } else {
        vec!["开始新的对话".to_owned(), opening]
    };
    Ok(Persona {
        persona_id: name.to_owned(),
        system_prompt,
        begin_dialogs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::ZlibEncoder, Compression};
    use serde_json::json;
    use std::io::Write;

    fn card(name: &str) -> Value {
        json!({"spec":"chara_card_v3", "data": {
            "name":name, "description":"{{char}} 是守护灯塔的成年人。",
            "personality":"轻快，坦率", "scenario":"海湾的雨夜",
            "first_mes":"{{user}}，要一起看潮汐吗？",
            "mes_example":"{{user}}: 好呀\\n{{char}}: 那就出发。"
        }})
    }

    fn chunk(output: &mut Vec<u8>, kind: &[u8; 4], payload: &[u8]) {
        output.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        let mut checked = kind.to_vec();
        checked.extend_from_slice(payload);
        output.extend_from_slice(&checked);
        output.extend_from_slice(&crc32fast::hash(&checked).to_be_bytes());
    }

    fn png(chunks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        let mut bytes = PNG.to_vec();
        chunk(
            &mut bytes,
            b"IHDR",
            &[0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0],
        );
        for (kind, payload) in chunks {
            chunk(&mut bytes, kind, payload);
        }
        chunk(&mut bytes, b"IEND", &[]);
        bytes
    }

    fn encoded(name: &str) -> Vec<u8> {
        STANDARD.encode(card(name).to_string()).into_bytes()
    }

    fn zlib(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn converts_v3_fields_and_literal_names() {
        let persona = convert(&card("鲸鱼$1"), "旅人").unwrap();
        for word in ["鲸鱼$1", "轻快，坦率", "海湾的雨夜", "那就出发", "旅人"] {
            assert!(persona.system_prompt.contains(word));
        }
        assert!(!persona.system_prompt.contains("{{char}}"));
        assert_eq!(
            persona.begin_dialogs,
            ["开始新的对话", "旅人，要一起看潮汐吗？"]
        );
        assert_eq!(
            serde_json::to_value(persona)
                .unwrap()
                .as_object()
                .unwrap()
                .len(),
            3
        );
    }

    #[test]
    fn v1_and_bom_json_work() {
        let source = card("澜汐")["data"].clone();
        let bytes = format!("\u{feff}{source}").into_bytes();
        assert_eq!(decode(&bytes).unwrap(), source);
        assert_eq!(convert(&source, "用户").unwrap().persona_id, "澜汐");
    }

    #[test]
    fn static_macro_matching_is_case_insensitive() {
        assert_eq!(
            render("{{ CHAR }} {{user}} {{original}} {{roll}}", "$1", "旅人"),
            "$1 旅人  {{roll}}"
        );
    }

    #[test]
    fn png_ccv3_takes_precedence_in_either_order() {
        let chara = [b"chara\0".as_slice(), &encoded("旧角色")].concat();
        let v3 = [b"ccv3\0".as_slice(), &encoded("新角色")].concat();
        for chunks in [
            vec![(b"tEXt", chara.clone()), (b"tEXt", v3.clone())],
            vec![(b"tEXt", v3), (b"tEXt", chara)],
        ] {
            assert_eq!(data(&decode(&png(&chunks)).unwrap())["name"], "新角色");
        }
    }

    #[test]
    fn png_accepts_compressed_and_international_text() {
        for (kind, prefix, raw) in [
            (b"zTXt", b"chara\0\0".as_slice(), zlib(&encoded("澜汐"))),
            (b"iTXt", b"ccv3\0\0\0\0\0".as_slice(), encoded("澜汐")),
            (
                b"iTXt",
                "ccv3\0\u{1}\0zh\0角色\0".as_bytes(),
                zlib(&encoded("澜汐")),
            ),
            (
                b"tEXt",
                b"chara\0".as_slice(),
                card("澜汐").to_string().into_bytes(),
            ),
        ] {
            let bytes = png(&[(kind, [prefix, &raw].concat())]);
            assert_eq!(data(&decode(&bytes).unwrap())["name"], "澜汐");
        }
    }

    #[test]
    fn corrupt_truncated_non_card_and_invalid_encoding_fail() {
        let good = png(&[(b"tEXt", [b"chara\0".as_slice(), &encoded("澜汐")].concat())]);
        let mut corrupt = good.clone();
        corrupt[45] ^= 1;
        assert!(decode(&corrupt).is_err());
        assert!(decode(&good[..good.len() - 5]).is_err());
        assert!(decode(&png(&[])).is_err());
        assert!(decode(&png(&[(b"tEXt", b"chara\0bad-base64!".to_vec())])).is_err());
        assert!(decode(&png(&[(b"iTXt", b"chara\0\x02\0\0\0bad".to_vec())])).is_err());
    }

    #[test]
    fn metadata_decompression_and_input_limits_are_bounded() {
        assert!(decode(&[]).is_err());
        assert!(decode(&vec![0; MAX_FILE + 1]).is_err());
        assert!(decode(&vec![b' '; MAX_JSON + 1]).is_err());
        let bomb = [
            b"chara\0\0".as_slice(),
            &zlib(&vec![b'a'; MAX_JSON * 2 + 1]),
        ]
        .concat();
        assert!(decode(&png(&[(b"zTXt", bomb)])).is_err());
        assert!(read_limited(b"12345".as_slice(), 4).is_err());
        assert_eq!(read_limited(b"1234".as_slice(), 4).unwrap(), b"1234");
    }

    #[test]
    fn invalid_json_errors_do_not_echo_private_input() {
        for bytes in [b"private-fixture".as_slice(), b"[]", &[0xff]] {
            let message = decode(bytes).unwrap_err().to_string();
            assert!(!message.contains("private-fixture"));
        }
    }

    #[test]
    fn lore_is_stable_sorted_filtered_and_static() {
        let mut value = card("澜汐");
        value["data"]["character_book"] = json!({"entries":[
            {"keys":["灯塔"],"content":"蓝色信号", "insertion_order":10},
            {"content":"不应出现", "enabled":false},
            {"content":"{{char}}驻守海湾", "constant":true,"insertion_order":0},
            {"content":"最后", "insertion_order":10}
        ]});
        value["data"]["extensions"] =
            json!({"script":"private-script", "url":"https://example.invalid/script.js"});
        let prompt = convert(&value, "用户").unwrap().system_prompt;
        assert!(prompt.contains("关键词（灯塔）"));
        assert!(prompt.find("澜汐驻守海湾").unwrap() < prompt.find("蓝色信号").unwrap());
        assert!(prompt.find("蓝色信号").unwrap() < prompt.find("最后").unwrap());
        for excluded in ["不应出现", "private-script", "script.js"] {
            assert!(!prompt.contains(excluded));
        }
    }

    #[test]
    fn opening_only_and_lore_only_cards_work() {
        for card in [
            json!({"name":"迎客者","first_mes":"欢迎"}),
            json!({"name":"潮汐镇","character_book":{"entries":[{"content":"蓝色路灯"}]}}),
        ] {
            assert!(convert(&card, "用户").is_ok());
        }
        assert!(convert(&json!({"name":"空卡"}), "用户").is_err());
        assert!(convert(&json!({"description":"没有名字"}), "用户").is_err());
    }

    #[test]
    fn kotlin_utf16_name_and_prompt_limits_match() {
        assert!(convert(
            &json!({"name":"🐳".repeat(61),"description":"设定"}),
            "用户"
        )
        .is_err());
        let mut value = card("澜汐");
        value["data"]["description"] = Value::String("a".repeat(66000));
        assert!(convert(&value, "用户").is_err());
        value["data"]["description"] = json!("设定");
        value["data"]["character_book"] = json!({"entries":vec![json!({});1001]});
        assert!(convert(&value, "用户").is_err());
    }

    #[test]
    fn bundled_android_cards_all_convert_offline() {
        let library: Value = serde_json::from_str(include_str!(
            "../../../../app/src/main/assets/bigfish/tavern-library.json"
        ))
        .unwrap();
        let templates = library["items"].as_array().unwrap();
        assert_eq!(templates.len(), 11);
        for template in templates {
            let persona = convert(&template["card"], "用户").unwrap();
            assert!(persona.system_prompt.encode_utf16().count() > 500);
        }
    }
}
