// SPDX-License-Identifier: GPL-3.0-or-later
//! Finds GitHub-style tables in a message and writes them as aligned columns in a code block.
//!
//! The parser is ported from Equicord's `src/equicordplugins/markdownTables/parser.ts`:
//! Vencord, a Discord client mod
//! Copyright (c) 2026 Vendicated and contributors
//!
//! Added here: code anywhere in the message and spoilers are left alone, and so is a table whose
//! links, mentions or timestamps would stop working inside a code block. A separator needs one
//! dash, as on GitHub, where the original asks for three.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Phoenix breaks longer lines of a code block, which would tear the columns apart.
const MOST_COLUMNS: usize = 90;
/// A column is not made narrower than this to fit.
const LEAST_COLUMN: usize = 8;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Align {
    Left,
    Center,
    Right,
}

struct Table {
    /// Empty for rows without a header.
    header: Vec<String>,
    align: Vec<Align>,
    rows: Vec<Vec<String>>,
    /// The first line after the table.
    next: usize,
}

/// `content` with its tables drawn as text, or `None` when it has none.
pub fn render_tables(content: &str) -> Option<String> {
    if !content.contains('|') {
        return None;
    }
    let raw: Vec<&str> = content.split_inclusive('\n').collect();
    let lines: Vec<&str> = raw
        .iter()
        .map(|l| l.trim_end_matches(['\r', '\n']))
        .collect();
    let skip = protected_lines(content, &raw);

    let mut out = String::with_capacity(content.len() * 2);
    let mut found = false;
    let mut at = 0;
    while at < lines.len() {
        let table = table_at(&lines, at, &skip).or_else(|| loose_rows_at(&lines, at, &skip));
        match table {
            Some(t) => {
                let source = raw[at..t.next].concat();
                if works_as_text(&source) {
                    draw(&t, &mut out);
                    out.push_str(&source[source.trim_end_matches(['\r', '\n']).len()..]);
                    found = true;
                } else {
                    out.push_str(&source);
                }
                at = t.next;
            }
            None => {
                out.push_str(raw[at]);
                at += 1;
            }
        }
    }
    found.then_some(out)
}

/// Whether nothing in the table needs the client to draw it: links, mentions, timestamps and
/// commands are dead text in a code block, and "```" would end it.
fn works_as_text(source: &str) -> bool {
    !["://", "<@", "<#", "<t:", "</", "<id:", "```"]
        .iter()
        .any(|s| source.contains(s))
}

/// Lines a table may not use: code blocks, inline code over several lines, and spoilers.
fn protected_lines(content: &str, raw: &[&str]) -> Vec<bool> {
    let code = code_ranges(content);
    let mut ranges: Vec<(usize, usize)> = code
        .iter()
        .copied()
        .filter(|&(s, e)| content[s..e].starts_with("```") || content[s..e].contains('\n'))
        .collect();
    ranges.extend(spoiler_ranges(content, &code));
    let mut start = 0;
    raw.iter()
        .map(|line| {
            let end = start + line.len();
            let hit = ranges.iter().any(|&(s, e)| s < end && e > start);
            start = end;
            hit
        })
        .collect()
}

/// Closed code blocks and inline code, as byte ranges.
fn code_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(found) = text[at..].find('`') {
        let start = at + found;
        let ticks = text[start..].bytes().take_while(|&b| b == b'`').count();
        // Three or more open a block; one or two are inline code.
        let fence = &"```"[..ticks.min(3)];
        let body = start + fence.len();
        match text[body..].find(fence) {
            Some(len) => {
                at = body + len + fence.len();
                out.push((start, at));
            }
            None => at = start + ticks,
        }
    }
    out
}

/// Spoilers. `||` is also an empty table cell, so two of them on one line always count, and a
/// pair over several lines only when the message has one at the start or end of a line.
fn spoiler_ranges(text: &str, code: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut bars = Vec::new();
    let mut at = 0;
    while let Some(found) = text[at..].find("||") {
        let bar = at + found;
        at = bar + 2;
        if !code.iter().any(|&(s, e)| bar >= s && bar < e) {
            bars.push(bar);
        }
    }
    let line_start = |bar: usize| text[..bar].rfind('\n').map_or(0, |n| n + 1);
    let at_edge = |&bar: &usize| {
        let before = &text[line_start(bar)..bar];
        let after = text[bar + 2..].split('\n').next().unwrap_or_default();
        before.trim().is_empty() || after.trim().is_empty()
    };
    let several_lines = bars.iter().any(at_edge);
    let same_line = bars
        .windows(2)
        .filter(|w| line_start(w[0]) == line_start(w[1]))
        .map(|w| (w[0], w[1] + 2));
    let pairs = bars
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|_| several_lines)
        .map(|w| (w[0], w[1] + 2));
    same_line.chain(pairs).collect()
}

/// Whether the byte at `at` follows an odd number of backslashes.
fn escaped(line: &str, at: usize) -> bool {
    let slashes = line.as_bytes()[..at]
        .iter()
        .rev()
        .take_while(|&&b| b == b'\\')
        .count();
    slashes % 2 == 1
}

fn has_plain_pipe(line: &str) -> bool {
    line.match_indices('|').any(|(i, _)| !escaped(line, i))
}

fn is_table_line(line: &str) -> bool {
    let trimmed = line.trim_start_matches(' ');
    let indent = line.len() - trimmed.len();
    let code = indent >= 4 || line.starts_with('\t');
    let fence = trimmed.starts_with("```") || trimmed.starts_with("~~~");
    let escaped_pipes = || line.match_indices('|').filter(|&(i, _)| escaped(line, i));
    !line.trim().is_empty()
        && !code
        && !fence
        && (has_plain_pipe(line) || escaped_pipes().count() >= 2)
}

fn has_outer_pipes(line: &str) -> bool {
    let line = line.trim();
    (line.starts_with('|') || line.starts_with("\\|")) && line.ends_with('|')
}

fn split_row(line: &str) -> Vec<String> {
    let unescaped;
    let mut row = line.trim();
    if !has_plain_pipe(row) {
        unescaped = row.replace("\\|", "|");
        row = &unescaped;
    }
    row = row.strip_prefix('|').unwrap_or(row);
    if row.ends_with('|') && !escaped(row, row.len() - 1) {
        row = &row[..row.len() - 1];
    }
    let mut cells = Vec::new();
    let mut cell = String::new();
    for (i, c) in row.char_indices() {
        match c {
            '|' if escaped(row, i) => {
                cell.pop();
                cell.push('|');
            }
            '|' => cells.push(std::mem::take(&mut cell).trim().to_string()),
            c => cell.push(c),
        }
    }
    cells.push(cell.trim().to_string());
    cells
}

fn separator(line: &str) -> Option<Vec<Align>> {
    if !is_table_line(line) {
        return None;
    }
    let cells = split_row(line);
    if cells.len() < 2 {
        return None;
    }
    cells
        .iter()
        .map(|cell| {
            let dashes = cell.strip_prefix(':').unwrap_or(cell);
            let dashes = dashes.strip_suffix(':').unwrap_or(dashes);
            if dashes.is_empty() || dashes.bytes().any(|b| b != b'-') {
                return None;
            }
            Some(match (cell.starts_with(':'), cell.ends_with(':')) {
                (true, true) => Align::Center,
                (false, true) => Align::Right,
                _ => Align::Left,
            })
        })
        .collect()
}

fn fit(mut cells: Vec<String>, width: usize) -> Vec<String> {
    cells.resize(width, String::new());
    cells
}

/// Whether the next line with text, from `from` on, is a row of the same table and not the
/// header of another.
fn goes_on(lines: &[&str], from: usize, skip: &[bool]) -> Option<usize> {
    let next = (from..lines.len()).find(|&i| skip[i] || !lines[i].trim().is_empty())?;
    let row = !skip[next] && is_table_line(lines[next]) && separator(lines[next]).is_none();
    let header = lines
        .get(next + 1)
        .is_some_and(|l| !skip[next + 1] && separator(l).is_some());
    (row && !header).then_some(next)
}

fn table_at(lines: &[&str], start: usize, skip: &[bool]) -> Option<Table> {
    if start + 1 >= lines.len() || skip[start] || skip[start + 1] || !is_table_line(lines[start]) {
        return None;
    }
    let header = split_row(lines[start]);
    if header.len() < 2 {
        return None;
    }
    let align = separator(lines[start + 1])?;
    let width = align.len();
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut at = start + 2;
    let mut end = at;
    while at < lines.len() && !skip[at] {
        if is_table_line(lines[at]) {
            rows.push(fit(split_row(lines[at]), width));
            at += 1;
            end = at;
            continue;
        }
        let Some(last) = rows.last_mut() else { break };
        let Some(next) = goes_on(lines, at + 1, skip) else {
            break;
        };
        if lines[at].trim().is_empty() {
            at = next;
        } else {
            // A line of prose between rows is the rest of a wrapped cell.
            let cell = &mut last[width - 1];
            *cell = format!("{cell} {}", lines[at].trim()).trim().to_string();
            at += 1;
        }
    }
    (!rows.is_empty()).then(|| Table {
        header: fit(header, width),
        align,
        rows,
        next: end,
    })
}

/// Two or more rows of at least three cells with pipes on both ends, without a header.
fn loose_rows_at(lines: &[&str], start: usize, skip: &[bool]) -> Option<Table> {
    let rows: Vec<Vec<String>> = lines[start..]
        .iter()
        .zip(&skip[start..])
        .take_while(|&(line, &skip)| !skip && is_table_line(line) && has_outer_pipes(line))
        .take_while(|(line, _)| separator(line).is_none())
        .map(|(line, _)| split_row(line))
        .take_while(|cells| cells.len() >= 3)
        .collect();
    if rows.len() < 2 {
        return None;
    }
    let width = rows[0].len();
    Some(Table {
        header: Vec::new(),
        align: vec![Align::Left; width],
        next: start + rows.len(),
        rows: rows.into_iter().map(|r| fit(r, width)).collect(),
    })
}

/// A cell as it reads without markup, which a code block would show as typed.
fn plain(cell: &str) -> String {
    let parts: Vec<&str> = cell.split('`').collect();
    let last = parts.len() - 1;
    let mut out = String::new();
    for (i, part) in parts.iter().enumerate() {
        if i % 2 == 1 && i < last {
            out.push_str(part);
            continue;
        }
        if i % 2 == 1 {
            out.push('`');
        }
        let mut part = emoji_names(part);
        for mark in ["**", "__", "~~"] {
            while let Some(open) = part.find(mark) {
                let Some(len) = part[open + 2..].find(mark) else {
                    break;
                };
                part.replace_range(open + 2 + len..open + 4 + len, "");
                part.replace_range(open..open + 2, "");
            }
        }
        out.push_str(&part);
    }
    out
}

/// `<:name:id>` and `<a:name:id>` as `:name:`.
fn emoji_names(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        rest = &rest[open..];
        let name = rest.find('>').and_then(|close| {
            let inside = &rest[1..close];
            let (name, id) = inside
                .strip_prefix("a:")
                .or_else(|| inside.strip_prefix(':'))?
                .split_once(':')?;
            let digits = !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
            digits.then_some((name, close))
        });
        match name {
            Some((name, close)) => {
                out.push_str(&format!(":{name}:"));
                rest = &rest[close + 1..];
            }
            None => {
                out.push('<');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

/// `cell` in lines of at most `width` columns, broken at spaces where it can be.
fn wrap(cell: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in cell.split_whitespace() {
        let line = lines.last_mut().expect("never empty");
        if !line.is_empty() && line.width() + 1 + word.width() <= width {
            line.push(' ');
        } else if !line.is_empty() {
            lines.push(String::new());
        }
        for c in word.chars() {
            let line = lines.last_mut().expect("never empty");
            if !line.is_empty() && line.width() + c.width().unwrap_or(0) > width {
                lines.push(c.to_string());
            } else {
                line.push(c);
            }
        }
    }
    lines
}

fn draw(table: &Table, out: &mut String) {
    let cells = |row: &Vec<String>| row.iter().map(|c| plain(c)).collect::<Vec<_>>();
    let header = cells(&table.header);
    let rows: Vec<Vec<String>> = table.rows.iter().map(cells).collect();
    let mut widths = vec![1; table.align.len()];
    for row in rows.iter().chain([&header]) {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.width());
        }
    }
    // The widest columns give way until the table fits.
    let between = 3 * (widths.len() - 1);
    let mut wrapped = false;
    while widths.iter().sum::<usize>() + between > MOST_COLUMNS {
        match widths.iter_mut().max() {
            Some(widest) if *widest > LEAST_COLUMN => *widest -= 1,
            _ => break,
        }
        wrapped = true;
    }
    let line = |row: &[String]| {
        let cells: Vec<Vec<String>> = row
            .iter()
            .zip(&widths)
            .map(|(cell, &width)| wrap(cell, width))
            .collect();
        let mut text = String::new();
        for i in 0..cells.iter().map(Vec::len).max().unwrap_or(0) {
            let parts: Vec<String> = cells
                .iter()
                .zip(&widths)
                .zip(&table.align)
                .map(|((lines, width), align)| {
                    let part = lines.get(i).map_or("", String::as_str);
                    let room = width.saturating_sub(part.width());
                    let left = match align {
                        Align::Left => 0,
                        Align::Center => room / 2,
                        Align::Right => room,
                    };
                    format!("{}{part}{}", " ".repeat(left), " ".repeat(room - left))
                })
                .collect();
            text.push_str(parts.join(" │ ").trim_end());
            text.push('\n');
        }
        text
    };
    let rule: Vec<String> = widths.iter().map(|w| "─".repeat(*w)).collect();
    let rule = rule.join("─┼─") + "\n";
    let body: Vec<String> = rows.iter().map(|r| line(r)).collect();
    out.push_str("```\n");
    if !header.is_empty() {
        out.push_str(&line(&header));
        out.push_str(&rule);
    }
    // With cells on several lines, a rule shows where a row ends.
    out.push_str(&body.join(if wrapped { &rule } else { "" }));
    out.push_str("```");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(text: &str) {
        assert_eq!(render_tables(text), None, "{text}");
    }

    #[test]
    fn a_table_becomes_aligned_columns() {
        let text = "Prices:\n| Item | Cost |\n|:-----|-----:|\n| Tea | 5 |\n| Coffee | 12 |\nDone";
        let want =
            "Prices:\n```\nItem   │ Cost\n───────┼─────\nTea    │    5\nCoffee │   12\n```\nDone";
        assert_eq!(render_tables(text).as_deref(), Some(want));
    }

    #[test]
    fn pipes_at_the_ends_are_optional_and_center_works() {
        let text = "a | bbb\n--- | :---:\nccc | d";
        let want = "```\na   │ bbb\n────┼────\nccc │  d\n```";
        assert_eq!(render_tables(text).as_deref(), Some(want));
    }

    #[test]
    fn a_short_separator_is_enough() {
        for rule in ["|:--|--:|", "|-|-|"] {
            assert!(
                render_tables(&format!("|a|b|\n{rule}\n|1|2|")).is_some(),
                "{rule}"
            );
        }
    }

    #[test]
    fn short_and_long_rows_fit_the_header() {
        let text = "|a|b|\n|---|---|\n|1|\n|1|2|3|";
        let want = "```\na │ b\n──┼──\n1 │\n1 │ 2\n```";
        assert_eq!(render_tables(text).as_deref(), Some(want));
    }

    #[test]
    fn escaped_pipes_stay_in_the_cell() {
        let text = "|a|b|\n|---|---|\n|x \\| y|2|";
        assert!(render_tables(text).unwrap().contains("x | y │ 2"));
    }

    #[test]
    fn wide_characters_take_two_columns() {
        let text = "|a|b|\n|---|---|\n|日本|1|\n|abcd|2|";
        assert!(
            render_tables(text)
                .unwrap()
                .contains("日本 │ 1\nabcd │ 2\n")
        );
    }

    #[test]
    fn a_table_too_wide_wraps_its_cells() {
        let long = "word ".repeat(30);
        let text = format!("|a|b|\n|---|---|\n|1|{long}|\n|2|{}|", "x".repeat(100));
        let out = render_tables(&text).unwrap();
        assert!(out.lines().all(|l| l.width() <= MOST_COLUMNS), "{out}");
        assert_eq!(out.matches("word").count(), 30);
        assert_eq!(out.matches('x').count(), 100);
        assert_eq!(out.matches('┼').count(), 2, "{out}");
        assert!(
            out.contains("\n1 │ word") && out.contains("\n  │ word"),
            "{out}"
        );
    }

    #[test]
    fn two_tables_and_a_wrapped_cell() {
        let text = "|a|b|\n|---|---|\n|1|2\nmore|\n\n|c|d|\n|---|---|\n|3|4|";
        let out = render_tables(text).unwrap();
        assert_eq!(out.matches("```").count(), 4, "{out}");
        let wrapped = "|a|b|\n|---|---|\n|1|two\nlines\n|3|4|";
        let out = render_tables(wrapped).unwrap();
        assert!(out.contains("1 │ two lines\n3 │ 4\n"), "{out}");
    }

    #[test]
    fn rows_without_a_header() {
        let text = "|a|b|c|\n|dd|e|f|";
        let want = "```\na  │ b │ c\ndd │ e │ f\n```";
        assert_eq!(render_tables(text).as_deref(), Some(want));
        same("|a|b|\n|c|d|");
        same("|only|one|row|");
    }

    #[test]
    fn code_is_left_alone() {
        let table = "|a|b|\n|---|---|\n|1|2|";
        same(&format!("```\n{table}\n```"));
        same(&format!("```md\n{table}```"));
        same(&format!("look ```\n{table}\n```"));
        same(&format!("`\n{table}\n`"));
        same("    |a|b|\n    |---|---|\n    |1|2|");
        let both = format!("```\n{table}\n```\n{table}");
        let out = render_tables(&both).unwrap();
        assert!(out.starts_with(&format!("```\n{table}\n```\n```\na │ b")));
        // Rendering what was rendered changes nothing.
        same(&out);
    }

    #[test]
    fn spoilers_stay_hidden() {
        same("||secret one||\n||secret two||");
        same("||\n|a|b|\n|---|---|\n|1|2|\n||");
        same("|||a|b|\n|---|---|\n|1|2|||");
        same("|a|b|c|\n|---|---|---|\n|x| ||secret|| |z|");
        // One empty cell in each row is no spoiler.
        assert!(render_tables("|a|b|c|\n|---|---|---|\n|1||2|\n|3||4|").is_some());
    }

    #[test]
    fn what_a_code_block_would_break_stays() {
        for cell in [
            "https://example.com",
            "[a](https://example.com)",
            "<@1>",
            "<#2>",
            "<t:0:R>",
        ] {
            same(&format!("|a|b|\n|---|---|\n|1|{cell}|"));
        }
    }

    #[test]
    fn markup_in_cells_is_dropped() {
        assert_eq!(plain("**bold** and ~~gone~~"), "bold and gone");
        assert_eq!(plain("`__init__` __under__"), "__init__ under");
        assert_eq!(plain("2 ** 3, a ` b"), "2 ** 3, a ` b");
        assert_eq!(plain("<:ok:123> <a:hi:4> 1 < 2"), ":ok: :hi: 1 < 2");
    }

    #[test]
    fn ordinary_text_is_left_alone() {
        same("a | b");
        same("this | that\nand | more");
        same("|a|b|\n|---|---|");
        same("|a|b|\n|:|:|\n|1|2|");
        same("no pipes");
    }
}
