use super::*;

const fn entry<'a>(id: &'a str, title: &'a str, category: &'a str, keywords: &'a str) -> Entry<'a> {
    Entry {
        id,
        title,
        keywords,
        category,
    }
}

/// The score of `query` against `entry`; `None` when a word matches nothing or the query
/// is empty.
fn score(query: &str, entry: &Entry<'_>) -> Option<i32> {
    let words = fold_words(query);
    if words.is_empty() {
        return None;
    }
    score_folded(&words, &Folded::new(entry), &mut Rows::default())
}

/// The order a fresh ranker (nothing cached) gives.
fn rank(query: &str, entries: &[Entry<'_>], recent: &[&str]) -> Vec<usize> {
    Ranker::default().rank(query, entries, recent)
}

fn sample() -> Vec<Entry<'static>> {
    vec![
        entry("file.save", "Save", "File", "write store"),
        entry("file.save_as", "Save As...", "File", "write copy"),
        entry("file.new", "New Design...", "File", "create blank"),
        entry(
            "file.export_png",
            "Export Diagram (PNG)...",
            "File",
            "picture",
        ),
        entry("file.export_asc", "Export Edited .asc", "File", "text"),
        entry("edit.undo", "Undo", "Edit", "history revert"),
        entry("edit.redo", "Redo", "Edit", "undo again"),
        entry("tiers.delete", "Delete Selected Tier", "Tiers", "remove"),
        entry("tiers.add_concave", "Add Concave Tier", "Tiers", "tool cut"),
        entry("solve.run", "Solve", "Solve", "calculate depths"),
    ]
}

fn titles(entries: &[Entry<'_>], order: &[usize]) -> Vec<String> {
    order
        .iter()
        .map(|&i| entries[i].title.to_string())
        .collect()
}

#[test]
fn a_word_must_match_as_a_subsequence() {
    let entries = sample();
    assert!(score("save", &entries[0]).is_some());
    assert!(score("sve", &entries[0]).is_some());
    assert!(score("saved", &entries[0]).is_none());
    assert!(score("zzz", &entries[0]).is_none());
}

#[test]
fn matching_ignores_case() {
    let entries = sample();
    assert_eq!(score("SAVE", &entries[0]), score("save", &entries[0]));
    assert_eq!(score("sAvE", &entries[0]), score("save", &entries[0]));
}

#[test]
fn an_exact_short_title_ranks_above_a_longer_one() {
    let entries = sample();
    let order = rank("save", &entries, &[]);
    let names = titles(&entries, &order);
    assert_eq!(names[0], "Save");
    assert_eq!(names[1], "Save As...");
}

#[test]
fn a_title_match_outranks_a_keyword_match() {
    let entries = sample();
    let order = rank("undo", &entries, &[]);
    let names = titles(&entries, &order);
    // "Redo" only has "undo" in its keywords.
    assert_eq!(names, vec!["Undo", "Redo"]);
}

#[test]
fn letters_in_one_run_beat_letters_scattered_over_the_title() {
    let entries = [
        entry("a", "Add Concave Tier", "Tiers", ""),
        entry("b", "Delete Selected Tier", "Tiers", ""),
    ];
    // "de" is an unbroken run at the start of "Delete", but scattered across
    // "Add Concave Tier".
    let order = rank("de", &entries, &[]);
    let names = titles(&entries, &order);
    assert_eq!(names[0], "Delete Selected Tier");
    assert_eq!(names.len(), 2);
}

#[test]
fn word_starts_beat_the_middle_of_a_word() {
    let entries = [
        entry("a", "Border", "Edit", ""),
        entry("b", "Open Document", "File", ""),
    ];
    // "od": the letters start two words in "Open Document", but sit inside "Border".
    let order = rank("od", &entries, &[]);
    assert_eq!(titles(&entries, &order), vec!["Open Document", "Border"]);
}

#[test]
fn every_word_of_a_query_has_to_match() {
    let entries = sample();
    let order = rank("export png", &entries, &[]);
    assert_eq!(titles(&entries, &order), vec!["Export Diagram (PNG)..."]);
    assert_eq!(rank("export zzz", &entries, &[]), Vec::<usize>::new());
}

#[test]
fn the_category_and_the_keywords_are_searched_too() {
    let entries = sample();
    let by_category = rank("tiers", &entries, &[]);
    assert_eq!(
        titles(&entries, &by_category),
        vec!["Delete Selected Tier", "Add Concave Tier"]
    );
    let by_keyword = rank("revert", &entries, &[]);
    assert_eq!(titles(&entries, &by_keyword), vec!["Undo"]);
}

#[test]
fn equal_scores_keep_the_table_order() {
    let entries = [
        entry("a", "Alpha", "X", ""),
        entry("b", "Alpha", "X", ""),
        entry("c", "Alpha", "X", ""),
    ];
    assert_eq!(rank("alpha", &entries, &[]), vec![0, 1, 2]);
}

#[test]
fn an_empty_query_lists_recent_commands_then_categories_alphabetically() {
    let entries = sample();
    let order = rank("", &entries, &["solve.run", "file.new"]);
    let names = titles(&entries, &order);
    assert_eq!(&names[..2], ["Solve", "New Design..."]);
    // The rest: Edit, File, Solve, Tiers; titles alphabetical within a category.
    assert_eq!(
        &names[2..],
        [
            "Redo",
            "Undo",
            "Export Diagram (PNG)...",
            "Export Edited .asc",
            "Save",
            "Save As...",
            "Add Concave Tier",
            "Delete Selected Tier",
        ]
    );
    assert_eq!(order.len(), entries.len());
}

#[test]
fn a_recent_id_that_no_longer_exists_is_skipped() {
    let entries = sample();
    let order = rank("  ", &entries, &["gone.away", "edit.undo"]);
    assert_eq!(entries[order[0]].id, "edit.undo");
    assert_eq!(order.len(), entries.len());
}

#[test]
fn a_search_ignores_the_recent_list() {
    let entries = sample();
    let with_recent = rank("save", &entries, &["solve.run"]);
    assert_eq!(with_recent, rank("save", &entries, &[]));
}

/// The scoring before the O(m x n) rewrite, kept as the oracle: every earlier start is
/// looked at for every letter.
fn reference_score_in(word: &[char], field: &str) -> Option<i32> {
    let hay: Vec<char> = field.chars().map(fold).collect();
    let (m, n) = (word.len(), hay.len());
    if m == 0 || m > n {
        return None;
    }
    let starts_word =
        |j: usize| -> bool { j == 0 || hay.get(j - 1).is_none_or(|prev| !prev.is_alphanumeric()) };
    let mut best: Vec<Option<i32>> = vec![None; n];
    for (i, &letter) in word.iter().enumerate() {
        let mut next: Vec<Option<i32>> = vec![None; n];
        for j in i..n {
            if hay[j] != letter {
                continue;
            }
            let here = BASE + if starts_word(j) { WORD_START } else { 0 };
            let before = if i == 0 {
                Some(-LEADING * i32::try_from(j.min(LEADING_CAP)).unwrap_or(0))
            } else {
                (i - 1..j)
                    .filter_map(|k| {
                        let prior = best[k]?;
                        let step = if k + 1 == j {
                            CONSECUTIVE
                        } else {
                            -GAP * i32::try_from((j - k - 1).min(GAP_CAP)).unwrap_or(0)
                        };
                        Some(prior + step)
                    })
                    .max()
            };
            if let Some(before) = before {
                next[j] = Some(here + before);
            }
        }
        best = next;
    }
    let mut score = best.into_iter().flatten().max()?;
    if let Some(at) = hay.windows(m).position(|window| window == word) {
        score += RUN_BONUS;
        if starts_word(at) {
            score += RUN_AT_WORD_START;
        }
        if at == 0 {
            score += RUN_AT_START;
        }
    }
    Some(score)
}

/// The prefix-maximum scoring and the shared rows give exactly the scores of the original
/// per-start scan, across Unicode, repeated letters, long fields, gaps beyond the cap and a
/// `Rows` that is reused from one call to the next.
#[test]
fn the_linear_scoring_equals_the_original_scan() {
    let fields = [
        "",
        "Save As...",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "a b a b a b a b a b a b a b a b a b a b",
        "Export Diagram (PNG) with a very long tail of words that keeps going on and on",
        "Grosse Straße ÄÖÜ äöü Éclair İstanbul",
        "x......................x......................x",
    ];
    let words = [
        "a", "aa", "aaa", "ab", "abab", "sve", "png", "xx", "xxx", "ae", "ssa", "ß", "ä", "é",
        "istanbul", "zzz", "e..x",
    ];
    let mut rows = Rows::default();
    for field in fields {
        let hay: Vec<char> = field.chars().map(fold).collect();
        for word in words {
            let word: Vec<char> = word.chars().map(fold).collect();
            assert_eq!(
                score_word_in(&word, &hay, &mut rows),
                reference_score_in(&word, field),
                "word {word:?} in {field:?}"
            );
        }
    }
}

/// The palette's ranker folds the command set once across keystrokes, folds again only when
/// the set changes, and ranks exactly like a fresh ranker.
#[test]
fn the_ranker_folds_the_commands_once_across_keystrokes() {
    let entries = sample();
    let mut ranker = Ranker::default();
    for query in ["s", "sa", "sav", "save", "export png", "undo", "zzz"] {
        assert_eq!(
            ranker.rank(query, &entries, &["solve.run"]),
            rank(query, &entries, &["solve.run"]),
            "{query}"
        );
    }
    assert_eq!(ranker.folds, 1, "seven keystrokes, one folding");
    assert_eq!(ranker.rank("", &entries, &[]), rank("", &entries, &[]));
    assert_eq!(ranker.folds, 1, "an empty query needs no folding");

    let mut changed = sample();
    changed[0].title = "Store";
    assert_eq!(
        ranker.rank("store", &changed, &[]),
        rank("store", &changed, &[])
    );
    assert_eq!(ranker.folds, 2, "a retitled command refolds");
    let fewer = &changed[..4];
    assert_eq!(ranker.rank("save", fewer, &[]), rank("save", fewer, &[]));
    assert_eq!(ranker.folds, 3, "a smaller command set refolds");
}

#[test]
fn an_empty_word_list_has_no_score() {
    let entries = sample();
    assert_eq!(score("", &entries[0]), None);
    assert_eq!(score("   ", &entries[0]), None);
}
