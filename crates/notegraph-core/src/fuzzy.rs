//! Fuzzy matching for pick lists: the query's characters must appear in
//! the candidate in order (case-insensitively), and matches at the start,
//! at word starts and in runs rank higher.

const MATCH: i32 = 16;
const START_BONUS: i32 = 24;
const WORD_START_BONUS: i32 = 16;
const RUN_BONUS: i32 = 12;
const GAP_PENALTY: i32 = 2;
/// The longest gap that is penalized; longer gaps cost the same.
const MAX_GAP: i32 = 8;

/// How well `query` matches `candidate`, or `None` if it does not. An
/// empty query matches everything with score 0.
pub fn score(query: &str, candidate: &str) -> Option<i32> {
    let query: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    if query.is_empty() {
        return Some(0);
    }
    let original: Vec<char> = candidate.chars().collect();
    let text: Vec<char> = candidate.chars().flat_map(char::to_lowercase).collect();
    if text.len() != original.len() {
        // Lowercasing changed the length (rare scripts): match as-is.
        return score_chars(&query, &original, &original);
    }
    score_chars(&query, &text, &original)
}

/// Dynamic programming over (query char, candidate position): `best[j]`
/// is the best score with the current query char matched at position `j`.
fn score_chars(query: &[char], text: &[char], original: &[char]) -> Option<i32> {
    let n = text.len();
    let mut best = vec![None::<i32>; n];
    for (i, &q) in query.iter().enumerate() {
        let mut next = vec![None; n];
        // Best score of the previous query char matched before `j`, with
        // the gap penalty applied up to `j`.
        let mut carried: Option<(i32, usize)> = None;
        for j in 0..n {
            if i > 0 && j > 0 {
                if let Some(prev) = best[j - 1] {
                    let replace =
                        carried.is_none_or(|(score, at)| prev > score - gap_cost(j - 1 - at));
                    if replace {
                        carried = Some((prev, j - 1));
                    }
                }
            }
            if text[j] != q {
                continue;
            }
            let bonus = MATCH + position_bonus(original, j);
            next[j] = if i == 0 {
                Some(bonus - gap_cost(j))
            } else {
                carried.map(|(score, at)| {
                    let gap = j - at - 1;
                    let run = if gap == 0 { RUN_BONUS } else { 0 };
                    score + bonus + run - gap_cost(gap)
                })
            };
        }
        best = next;
    }
    best.into_iter().flatten().max()
}

fn gap_cost(gap: usize) -> i32 {
    (gap as i32).min(MAX_GAP) * GAP_PENALTY
}

fn position_bonus(text: &[char], j: usize) -> i32 {
    if j == 0 {
        return START_BONUS;
    }
    let (prev, here) = (text[j - 1], text[j]);
    let word_start = !prev.is_alphanumeric() && here.is_alphanumeric();
    let camel = prev.is_lowercase() && here.is_uppercase();
    if word_start || camel {
        WORD_START_BONUS
    } else {
        0
    }
}

/// The indices of `items` that match `query`, best first. Ties keep the
/// shorter item first, then the original order.
pub fn rank<S: AsRef<str>>(query: &str, items: &[S]) -> Vec<usize> {
    let mut scored: Vec<(i32, usize, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            let item = item.as_ref();
            score(query, item).map(|s| (s, item.chars().count(), i))
        })
        .collect();
    if query.is_empty() {
        return scored.into_iter().map(|(_, _, i)| i).collect();
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    scored.into_iter().map(|(_, _, i)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranked<'a>(query: &str, items: &[&'a str]) -> Vec<&'a str> {
        rank(query, items).into_iter().map(|i| items[i]).collect()
    }

    #[test]
    fn requires_chars_in_order_ignoring_case() {
        assert!(score("jbm", "JetBrains Mono").is_some());
        assert!(score("MONO", "JetBrains Mono").is_some());
        assert!(score("mbj", "JetBrains Mono").is_none());
        assert!(score("monoo", "JetBrains Mono").is_none());
    }

    #[test]
    fn empty_query_keeps_everything_in_order() {
        let items = ["b", "a", "c"];
        assert_eq!(ranked("", &items), items);
    }

    #[test]
    fn prefix_and_word_starts_beat_scattered_matches() {
        let items = ["Liberation Mono", "DejaVu Sans Mono", "Monospace Sans"];
        assert_eq!(ranked("mono", &items)[0], "Monospace Sans");
        let items = ["Fira Code Mono", "Free Mono"];
        assert_eq!(ranked("fm", &items)[0], "Free Mono");
        let items = ["Noto Sans Mono", "DejaVu Sans Mono", "Droid Sans Mono"];
        assert_eq!(ranked("dsm", &items)[0], "Droid Sans Mono");
    }

    #[test]
    fn runs_beat_gaps() {
        assert!(score("rust", "rust notes") > score("rust", "rough stuff"));
    }

    #[test]
    fn ties_prefer_shorter_items() {
        let items = ["Hack Nerd Font", "Hack"];
        assert_eq!(ranked("hack", &items), ["Hack", "Hack Nerd Font"]);
    }

    #[test]
    fn non_ascii_text_matches() {
        assert!(score("öl", "Ölmalerei").is_some());
        assert!(score("ß", "Straße").is_some());
    }
}
