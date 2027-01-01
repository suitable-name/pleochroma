//! The job memory paragraph of the serve help, the README and the architecture document: every
//! term of the admission formula, the fallback to fewer lanes and the 8K figure. The amounts are
//! literals here; `src/coordinator/job/admission_bytes_tests.rs` holds the code to the same ones.

use super::tree::read_doc;
use pleochroma_worker::cli::HelpTopic;

const HELP: &str = "the serve help";
const README: &str = "README.md";
const ARCHITECTURE: &str = "docs/architecture.md";

/// The bytes a `7680 x 4320` job with one lane and no extras costs: 48 per pixel for the job,
/// 48 for the lane and 12 for each of its two parked frames.
const EIGHT_K_ONE_LANE_BYTES: u64 = 7680 * 4320 * (48 + 48 + 2 * 12);

/// The 8K figure as the pages write it: MiB to the nearest hundred.
const fn eight_k_mib() -> u64 {
    const HUNDRED_MIB: u64 = 100 * 1024 * 1024;
    (EIGHT_K_ONE_LANE_BYTES + HUNDRED_MIB / 2) / HUNDRED_MIB * 100
}

/// The words of the paragraph on `--max-job-memory-mib` in `text`, or `None` without one.
fn paragraph(source: &str, text: &str) -> Option<String> {
    let opening = match source {
        HELP => "    --max-job-memory-mib <n>",
        README => "| `--max-job-memory-mib <n>` |",
        _ => "Limits (`src/coordinator/job/limits.rs`)",
    };
    let words: Vec<&str> = text
        .lines()
        .skip_while(|line| !line.starts_with(opening))
        .enumerate()
        .take_while(|(at, line)| *at == 0 || !(line.is_empty() || line.starts_with("    --")))
        .flat_map(|(_, line)| line.split_whitespace())
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// What the paragraph of `source` leaves out or states differently.
fn problems(source: &str, text: &str) -> Vec<String> {
    let Some(found) = paragraph(source, text) else {
        return vec![format!("{source}: no paragraph on --max-job-memory-mib")];
    };
    let product = |bytes: u32| {
        if source == HELP {
            format!("width x height x {bytes}")
        } else {
            format!("`width × height × {bytes}`")
        }
    };
    let (base, parked) = (product(48), product(12));
    [
        format!("Each job is charged {base} bytes"),
        format!("plus {base} bytes for every lane"),
        format!("{parked} bytes for every lane and one more"),
        format!("contribution adds {parked} bytes"),
        "12 bytes for every texel the coordinator decodes".to_owned(),
        "lanes do not all fit runs on fewer".to_owned(),
        "refused, not queued".to_owned(),
        format!("about {} MiB with one lane", eight_k_mib()),
    ]
    .iter()
    .filter(|needle| !found.contains(needle.as_str()))
    .map(|needle| format!("{source}: the job memory paragraph does not say `{needle}`"))
    .collect()
}

fn texts() -> [(&'static str, String); 3] {
    [
        (HELP, HelpTopic::Serve.usage().to_owned()),
        (README, read_doc(README).text),
        (ARCHITECTURE, read_doc(ARCHITECTURE).text),
    ]
}

/// The three texts state the admission formula. A 36-byte lane, a missing parked
/// frame, a 2700 MiB figure or a removed paragraph in any one of them fails.
#[test]
fn the_job_memory_paragraphs_state_the_admission_formula() {
    let found: Vec<String> = texts()
        .iter()
        .flat_map(|(source, text)| problems(source, text))
        .collect();
    super::assert_none("the job memory budget", &found);
}

/// The 8K figure is the arithmetic of the formula, and the code charges the terms the
/// pages name.
#[test]
fn the_8k_figure_is_the_formula_rounded_to_hundreds_of_mib() {
    assert_eq!(EIGHT_K_ONE_LANE_BYTES, 3_981_312_000);
    // 3796.875 MiB.
    assert_eq!(EIGHT_K_ONE_LANE_BYTES * 8 / (1024 * 1024), 3796 * 8 + 7);
    assert_eq!(eight_k_mib(), 3800);
    #[cfg(feature = "worker")]
    {
        use pleochroma_worker::coordinator::{job_bytes, lane_bytes, parked_bytes};
        assert_eq!(job_bytes(1, 1), 48);
        assert_eq!(lane_bytes(1, 1, 1), 48);
        assert_eq!(parked_bytes(1, 1, 1), 24);
    }
}

/// The check itself sees a wrong amount, a missing parked frame and a missing
/// paragraph in each text, and names the text.
#[test]
fn a_wrong_or_missing_job_memory_paragraph_is_reported_for_its_text() {
    for (source, text) in texts() {
        assert_eq!(problems(source, &text), [] as [String; 0]);
        let amount = text.replace("3800 MiB", "2700 MiB");
        let parked = text.replace("and one more", "and no more");
        let gone = text
            .replace("--max-job-memory-mib <n>", "--max-job-memory <n>")
            .replace("Limits (`src", "Bounds (`src");
        for wrong in [amount, parked, gone] {
            assert_ne!(wrong, text, "{source}: nothing was changed");
            let found = problems(source, &wrong);
            assert!(
                found.first().is_some_and(|first| first.starts_with(source)),
                "{source}: {found:?}"
            );
        }
    }
}
