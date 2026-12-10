use serde::Serialize;
use serde_json::ser::{CharEscape, Formatter};
use serde_json::Value;

#[derive(Debug, Clone, Copy, Default)]
pub struct HtmlEscapingFormatter;

impl Formatter for HtmlEscapingFormatter {
    fn write_string_fragment<W>(&mut self, writer: &mut W, fragment: &str) -> std::io::Result<()>
    where
        W: ?Sized + std::io::Write,
    {
        let mut rest = fragment;
        while let Some(index) = rest.find(['<', '>', '&', '\u{2028}', '\u{2029}']) {
            let (head, tail) = rest.split_at(index);
            writer.write_all(head.as_bytes())?;
            let mut chars = tail.chars();
            let escaped = chars.next().expect("find returned a char boundary");
            writer.write_all(escape(escaped).as_bytes())?;
            rest = chars.as_str();
        }
        writer.write_all(rest.as_bytes())
    }

    fn write_char_escape<W>(
        &mut self,
        writer: &mut W,
        char_escape: CharEscape,
    ) -> std::io::Result<()>
    where
        W: ?Sized + std::io::Write,
    {
        let mut default = serde_json::ser::CompactFormatter;
        default.write_char_escape(writer, char_escape)
    }

    fn write_f64<W>(&mut self, writer: &mut W, value: f64) -> std::io::Result<()>
    where
        W: ?Sized + std::io::Write,
    {
        writer.write_all(crate::vendor::ruby_json::float_to_json(value).as_bytes())
    }

    fn write_f32<W>(&mut self, writer: &mut W, value: f32) -> std::io::Result<()>
    where
        W: ?Sized + std::io::Write,
    {
        self.write_f64(writer, f64::from(value))
    }
}

fn escape(character: char) -> &'static str {
    match character {
        '<' => "\\u003c",
        '>' => "\\u003e",
        '&' => "\\u0026",
        '\u{2028}' => "\\u2028",
        '\u{2029}' => "\\u2029",
        _ => unreachable!("only the five ESCAPED_CHARS reach here"),
    }
}

pub fn escape_generated(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for character in json.chars() {
        match character {
            '<' | '>' | '&' | '\u{2028}' | '\u{2029}' => out.push_str(escape(character)),
            _ => out.push(character),
        }
    }
    out
}

pub fn encode_node(
    node: &crate::vendor::ruby_json::Node,
) -> Result<String, crate::vendor::ruby_json::GeneratorError> {
    Ok(escape_generated(&crate::vendor::ruby_json::generate(node)?))
}

pub fn encode(value: &Value) -> String {
    let mut out = Vec::with_capacity(128);
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, HtmlEscapingFormatter);
    value
        .serialize(&mut serializer)
        .expect("serde_json::Value always serializes");
    String::from_utf8(out).expect("serde_json emits UTF-8")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_five_escaped_chars_match_rails() {
        assert_eq!(
            encode(&json!({ "content": "<p>a & b</p>" })),
            "{\"content\":\"\\u003cp\\u003ea \\u0026 b\\u003c/p\\u003e\"}"
        );
        assert_eq!(
            encode(&json!("line\u{2028}sep\u{2029}para")),
            "\"line\\u2028sep\\u2029para\""
        );
    }

    #[test]
    fn ordinary_json_escaping_is_unchanged() {
        assert_eq!(encode(&json!("a\"b\nc\u{1}")), "\"a\\\"b\\nc\\u0001\"");
        assert_eq!(
            encode(&json!("h\u{e9}llo \u{2192}")),
            "\"h\u{e9}llo \u{2192}\""
        );
    }

    #[test]
    fn floats_use_the_json_gems_writer_not_serde_json_default() {
        assert_eq!(encode(&json!(1e20)), "1e+20");
        assert_eq!(encode(&json!(1e-5)), "0.00001");
        assert_eq!(encode(&json!(1.0)), "1.0");
        assert_eq!(encode(&json!(-0.0)), "-0.0");
        assert_eq!(
            encode(&json!({ "aspect": 1.7777777777777777 })),
            "{\"aspect\":1.7777777777777777}"
        );
    }

    #[test]
    fn key_order_is_preserved() {
        let value = json!({ "b": 1, "a": 2 });
        assert_eq!(encode(&value), "{\"b\":1,\"a\":2}");
    }
}
