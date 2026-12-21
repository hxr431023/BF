//! LERF 语言文件解析器 —— 按《LERF 语言文件解析器说明》逐条实现。
//!
//! 这份实现对齐的是 BackendMathLibrary Linux 版 `libCalcManager.so` 里
//! `parse_lerf_file` / `load_lerf_table` / `lerf_lookup` 的真实行为，
//! 不是「LERF 大概应该长这样」的理想化版本。关键约定：
//!
//! * 编码 UTF-8、不带 BOM；行尾 LF / CRLF 都行（去掉行尾 `\r`）。
//! * 五类行：魔数 `LERF.utf8`、版本串 `<产品>.V<x>.<y>.<z>`、占位 `0`、
//!   注释（行首 `#`）、条目。前四类都不校验，靠「不以 `<` 开头、也没有 `=`」被安静跳过。
//! * 条目两种形态：
//!   - `<id>正文<id>`：id 是第一个 `<` 与第一个 `>` 之间的原文（**原样保留空格**），
//!     正文是 `>` 之后到行尾；正文里 `rfind("<id>")` 命中就从此处截断（后半截丢失）；
//!   - `key=value`：`=` 必须在第 1 个字节之后（`=value` 整行丢弃）。
//! * 空行跳过；`#` 只有行首才算注释，行中的 `#` 属于正文。
//! * 重复 id：后出现的覆盖先出现的。不校验 id 字符集、不校验重复、不限正文字长。
//! * 一个条目都没有（或文件打不开）→ `None`；**不**代表文件头合规。
//! * 语言白名单只有 `zh`，其余一切（`zh-CN`、`ZH`、空串）都当 `en`；
//!   请求的语言解析失败时回落 `en`，所以「回落成功」对外也算失败。

use std::collections::BTreeMap;
use std::path::Path;

/// 解析结果：id → 正文。用 `BTreeMap` 是为了「重复 id 后者覆盖」以及可重复遍历。
pub type Table = BTreeMap<String, String>;

/// 解析一整份 LERF 文本；零条目返回 `None`
pub fn parse_str(text: &str) -> Option<Table> {
    let mut table = Table::new();

    // 不能用 str::lines()：它已经吃掉 \r，但也吃掉尾随空行；
    // 这里按 \n 切、自己剥 \r，行为与逐行读文件一致。
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.is_empty() {
            continue;
        }
        if line.starts_with('#') {
            continue;
        }

        if line.starts_with('<') {
            // `<id`（缺右尖括号）→ 整行丢弃
            let Some(gt) = line.find('>') else { continue };
            let id = &line[1..gt];
            let mut body = &line[gt + 1..];
            let tail = format!("<{id}>");
            if let Some(pos) = body.rfind(&tail) {
                body = &body[..pos];
            }
            table.insert(id.to_string(), body.to_string());
        } else {
            match line.find('=') {
                // `=value`（= 在行首）→ 整行丢弃
                Some(eq) if eq > 0 => {
                    table.insert(line[..eq].to_string(), line[eq + 1..].to_string());
                }
                _ => {}
            }
        }
    }

    if table.is_empty() {
        None
    } else {
        Some(table)
    }
}

/// 解析字节流（UTF-8；带 BOM 也不会崩，见说明文档 6.1）
pub fn parse_bytes(bytes: &[u8]) -> Option<Table> {
    parse_str(&String::from_utf8_lossy(bytes))
}

/// 解析一个文件：打不开或零条目 → `None`
pub fn parse_file(path: &Path) -> Option<Table> {
    let bytes = std::fs::read(path).ok()?;
    parse_bytes(&bytes)
}

/// 语言代码归一：只有 `zh` 算中文，其余一律 `en`
pub fn normalize_lang(lang: &str) -> &'static str {
    if lang == "zh" {
        "zh"
    } else {
        "en"
    }
}

/// 查一条文案：命中返回正文，未命中**原样返回 id 本身**（不返回空串）
pub fn lookup<'a>(table: &'a Table, id: &'a str) -> &'a str {
    match table.get(id) {
        Some(s) => s.as_str(),
        None => id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: &str = "LERF.utf8\nBF.V0.8.0\n0\n<msg.ok>成功<msg.ok>\n<err.div>除数不能为零<err.div>\n";

    #[test]
    fn minimal_file() {
        let t = parse_str(MIN).expect("table");
        assert_eq!(t.len(), 2);
        assert_eq!(lookup(&t, "msg.ok"), "成功");
        assert_eq!(lookup(&t, "err.div"), "除数不能为零");
        // 未命中 → 原样返回 id
        assert_eq!(lookup(&t, "no.such.id"), "no.such.id");
    }

    #[test]
    fn header_is_not_validated() {
        // 头三行写错也照跑：它们不以 '<' 开头、也没有 '='
        let t = parse_str("LERF.utf16\nwhatever\n1\n<k>v<k>\n").expect("table");
        assert_eq!(lookup(&t, "k"), "v");
    }

    #[test]
    fn id_keeps_spaces() {
        // `< msg.ok>` 的 id 是 " msg.ok"（带前导空格），查 "msg.ok" 查不到
        let t = parse_str("< msg.ok>成功< msg.ok>\n").expect("table");
        assert_eq!(lookup(&t, " msg.ok"), "成功");
        assert_eq!(lookup(&t, "msg.ok"), "msg.ok");
    }

    #[test]
    fn body_truncated_at_same_id() {
        // rfind 命中的是**最后**一个 <同id>：尾部终止符去掉，正文里更早的 <k> 留着
        let t = parse_str("<k>aa<k>bb<k>\n").expect("table");
        assert_eq!(lookup(&t, "k"), "aa<k>bb");
        // 尾部没写终止符时，正文原样保留（说明文档 6.3 只保证 rfind 截断）
        let t = parse_str("<k>aa<k>bb\n").expect("table");
        assert_eq!(lookup(&t, "k"), "aa");
    }

    #[test]
    fn later_duplicate_wins() {
        let t = parse_str("<k>first<k>\n<k>second<k>\n").expect("table");
        assert_eq!(lookup(&t, "k"), "second");
    }

    #[test]
    fn empty_body_is_legal() {
        let t = parse_str("<k><k>\n").expect("table");
        assert_eq!(lookup(&t, "k"), "");
    }

    #[test]
    fn missing_close_bracket_drops_line() {
        // 整行没有 '>' → 丢弃
        assert!(parse_str("<kv\n").is_none());
    }

    #[test]
    fn equals_at_line_start_drops_line() {
        assert!(parse_str("=value\n").is_none());
    }

    #[test]
    fn key_value_form() {
        let t = parse_str("msg.ok=好\n  spaced =x\n").expect("table");
        assert_eq!(lookup(&t, "msg.ok"), "好");
        // 键名原样保留空格
        assert_eq!(lookup(&t, "  spaced "), "x");
    }

    #[test]
    fn hash_only_at_line_start() {
        let t = parse_str("# note <k>gone<k>\n<k>#1 tab\there<k>\n").expect("table");
        assert_eq!(lookup(&t, "k"), "#1 tab\there");
    }

    #[test]
    fn crlf_and_bom() {
        // CRLF 去掉 \r；BOM 落在第 1 行（魔数行）→ 无害
        let t = parse_str("\u{feff}LERF.utf8\r\nBF.V0.8.0\r\n0\r\n<k>v<k>\r\n").expect("table");
        assert_eq!(lookup(&t, "k"), "v");
    }

    #[test]
    fn empty_lines_skipped() {
        let t = parse_str("\n\n<k>v<k>\n\n").expect("table");
        assert_eq!(t.len(), 1);
    }

    #[test]
    fn no_entries_means_none() {
        assert!(parse_str("LERF.utf8\nBF.V0.8.0\n0\n").is_none());
        assert!(parse_str("").is_none());
    }

    #[test]
    fn lang_whitelist() {
        assert_eq!(normalize_lang("zh"), "zh");
        assert_eq!(normalize_lang("zh-CN"), "en");
        assert_eq!(normalize_lang("ZH"), "en");
        assert_eq!(normalize_lang(""), "en");
        assert_eq!(normalize_lang("ja"), "en");
    }
}
