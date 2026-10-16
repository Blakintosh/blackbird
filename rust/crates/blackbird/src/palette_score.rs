//! Command palette ranking, ported from `CommandPaletteDialogViewModel.cs` (BB-PAL-01). Lower is better.

/// Exact, then prefix, then a word start, then anywhere, then the query's letters in order.
pub fn name_score(name: &str, query: &str) -> Option<usize> {
    if name.is_empty() {
        return None;
    }
    let name_l = name.to_lowercase();
    let query_l = query.to_lowercase();
    if name_l == query_l {
        return Some(0);
    }
    if name_l.starts_with(&query_l) {
        return Some(1);
    }
    if let Some(index) = name_l.find(&query_l)
        && index > 0
    {
        return Some(if is_word_start(&name_l, index) { 2 } else { 10 + char_index(&name_l, index) });
    }
    // The query's letters in order ("cr" for Castle Redux), scored by how tightly they sit.
    let chars: Vec<char> = name_l.chars().collect();
    let (mut from, mut first, mut last) = (0usize, None, 0usize);
    for ch in query_l.chars() {
        let pos = chars[from..].iter().position(|c| *c == ch)? + from;
        first.get_or_insert(pos);
        last = pos;
        from = pos + 1;
    }
    let first = first.unwrap_or(0);
    Some(200 + (last - first) + first)
}

/// Details and keywords match only where a word starts, never as scattered letters.
pub fn text_score(text: &str, query: &str) -> Option<usize> {
    if text.is_empty() || query.is_empty() {
        return None;
    }
    let text_l = text.to_lowercase();
    let query_l = query.to_lowercase();
    let mut start = 0;
    while let Some(found) = text_l[start..].find(&query_l) {
        let index = start + found;
        if is_word_start(&text_l, index) {
            return Some(50);
        }
        start = index + text_l[index..].chars().next().map(char::len_utf8).unwrap_or(1);
    }
    None
}

/// The best of several scores (None when nothing matched).
pub fn best(scores: impl IntoIterator<Item = Option<usize>>) -> Option<usize> {
    scores.into_iter().flatten().min()
}

fn is_word_start(text: &str, byte_index: usize) -> bool {
    byte_index == 0 || text[..byte_index].chars().next_back().is_none_or(|c| !c.is_alphanumeric())
}

fn char_index(text: &str, byte_index: usize) -> usize {
    text[..byte_index].chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_pal_01_name_scores_rank_exact_prefix_word_anywhere_letters() {
        assert_eq!(name_score("Build", "build"), Some(0));
        assert_eq!(name_score("Build & run", "build"), Some(1));
        assert_eq!(name_score("Copy log", "log"), Some(2));
        assert_eq!(name_score("Castle Redux", "edu"), Some(10 + 8));
        assert_eq!(name_score("Castle Redux", "cr"), Some(200 + 7));
        assert_eq!(name_score("Castle Redux", "zz"), None);
        assert_eq!(name_score("", "a"), None);
    }

    #[test]
    fn bb_pal_01_text_matches_only_at_word_starts() {
        assert_eq!(text_score("Open the Radiant level editor", "level"), Some(50));
        assert_eq!(text_score("Open the Radiant level editor", "evel"), None);
        assert_eq!(text_score("", "x"), None);
        assert_eq!(best([None, Some(50), Some(2)]), Some(2));
        assert_eq!(best([None, None]), None);
    }
}
