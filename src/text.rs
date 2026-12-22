use std::ops::Range;

use unicode_width::UnicodeWidthStr;

pub fn prefix(text: &str, room: usize) -> usize {
    let mut end = 0;
    for (i, ch) in text.char_indices() {
        let next = i + ch.len_utf8();
        if text[..next].width() > room {
            break;
        }
        end = next;
    }
    end
}

pub fn fit(text: &str, room: usize) -> String {
    let cut = &text[..prefix(text, room)];
    format!("{cut}{}", " ".repeat(room.saturating_sub(cut.width())))
}

pub fn wrap(text: &str, width: usize) -> Vec<Range<usize>> {
    let width = width.max(1);
    let mut rows = Vec::new();
    let (mut start, mut at, mut used) = (0, 0, 0);
    for word in text.split_inclusive(' ') {
        let end = at + word.trim_end_matches(' ').len();
        if used > 0 && end > at && used + text[at..end].width() > width {
            rows.push(start..at);
            (start, used) = (at, 0);
        }
        while used == 0 && start < end {
            let first = text[start..].chars().next().map_or(1, char::len_utf8);
            let cut = start + prefix(&text[start..end], width).max(first);
            if cut >= end {
                break;
            }
            rows.push(start..cut);
            start = cut;
        }
        at += word.len();
        used = text[start..at].width();
    }
    rows.push(start..text.len());
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str, width: usize) -> Vec<&str> {
        wrap(text, width).into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn wraps_words_and_splits_what_is_too_long() {
        assert_eq!(rows("", 5), [""]);
        assert_eq!(rows("fix the bug", 20), ["fix the bug"]);
        assert_eq!(rows("fix the bug", 7), ["fix the ", "bug"]);
        assert_eq!(rows("see abcdefghij now", 4), ["see ", "abcd", "efgh", "ij ", "now"]);
        assert_eq!(rows("日本語日本", 4), ["日本", "語日", "本"]);
        assert_eq!(rows("日本", 1), ["日", "本"]);
    }

    #[test]
    fn fits_text_to_an_exact_width() {
        for text in ["", "short", "a much longer title", "❤️❤️❤️❤️❤️", "日本語のタイトル", "👩‍👩‍👧 family", "1️⃣2️⃣3️⃣4️⃣5️⃣6️⃣"] {
            assert_eq!(fit(text, 7).width(), 7, "{text}");
        }
    }
}
