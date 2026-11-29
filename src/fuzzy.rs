// SPDX-License-Identifier: GPL-3.0-or-later

//! Small fuzzy matcher used to tolerate typos in extension searches.

/// Score a candidate against a query. Higher is better; negative means no
/// useful match. Exact substrings rank above subsequence matches, which rank
/// above near edit-distance matches.
pub fn score(query: &str, candidate: &str) -> i32 {
    let query: String = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    let candidate_lower: String = candidate.chars().flat_map(char::to_lowercase).collect();
    if query.is_empty() {
        return 0;
    }
    if candidate_lower.is_empty() {
        return -1;
    }

    if let Some(position) = candidate_lower.find(&query) {
        return 1000 - (position as i32) * 2;
    }

    let wanted: Vec<char> = query.chars().collect();
    let have: Vec<char> = candidate_lower.chars().collect();
    let mut next = 0usize;
    let mut gaps = 0i32;
    for (index, ch) in have.iter().enumerate() {
        if *ch == wanted[next] {
            next += 1;
            if next == wanted.len() {
                return 500 - gaps * 3 - index as i32;
            }
        } else {
            gaps += 1;
        }
    }

    let distance = levenshtein(&wanted, &have);
    let tolerance = (query.chars().count() / 3).max(2);
    if distance <= tolerance {
        200 - (distance as i32) * 10
    } else {
        -1
    }
}

/// Sort candidates by relevance to `query`, keeping only positive scores.
pub fn sort_by_score<T, F>(query: &str, candidates: &mut Vec<T>, text: F)
where
    F: Fn(&T) -> &str,
{
    candidates.sort_by_key(|candidate| -score(query, text(candidate)));
    candidates.retain(|candidate| score(query, text(candidate)) >= 0);
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut current = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            let substitution = previous[j] + usize::from(ca != cb);
            current[j + 1] = (current[j] + 1).min(substitution).min(previous[j + 1] + 1);
        }
        previous = current;
    }
    previous[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_substring_scores_highest() {
        let exact = score("dash to dock", "Dash to Dock");
        let subsequence = score("dtd", "Dash to Dock");
        assert!(exact > subsequence);
        assert!(subsequence > 0);
    }

    #[test]
    fn tolerates_typos() {
        assert!(score("dash to dok", "Dash to Dock") > 0);
        assert!(score("dash to dockk", "Dash to Dock") > 0);
        assert!(score("weathr", "Weather Extension") > 0);
    }

    #[test]
    fn unrelated_text_is_rejected() {
        assert!(score("completely different", "Dash to Dock") < 0);
    }

    #[test]
    fn sorting_puts_best_match_first() {
        let mut items = vec!["Dash to Dock", "Weather", "Dock to Dash"];
        sort_by_score("dash to dok", &mut items, |item| item);
        assert_eq!(items.first(), Some(&"Dash to Dock"));
    }
}
