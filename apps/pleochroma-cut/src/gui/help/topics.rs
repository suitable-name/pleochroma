//! Topic ids: how the program points at a place in the manual.
//!
//! A topic id is `"<chapter file name without .md>#<section anchor>"` (the anchor is
//! optional: `"15-planning-a-rough"` is the chapter's first page). Anchors follow
//! [`slug`](pleochroma_editor::help::markdown::slug), so `## The tier form` is `the-tier-form`.
//!
//! Panels refer to topics by name, as in `HelpButton { topic: HelpTopics.tier-form }`.
//! Rust uses the constants below and Slint uses `HelpTopics` in `ui/models/help.slint`.
//! When a section moves or its heading changes, update the value in both registries and
//! keep the name. Tests compare the registries and resolve each id against the manual.

use super::manual::{self, ManualChapter};

/// The manual's contents page.
pub const CONTENTS: &str = manual::CONTENTS_STEM;
/// The Tier tab's form: angle, Meets, name, indices.
pub const TIER_FORM: &str = "04-editing-tiers#the-tier-form";
/// The Tier tab while it shows the concave tier form.
pub const CONCAVE_TIER: &str = "16-concave-tiers#adding-a-concave-tier";
/// The Preform tab: proportions and yield.
pub const PREFORM_TAB: &str = "04-editing-tiers#preform-proportions-and-yield";
/// The Optimize tab.
pub const OPTIMIZE_TAB: &str = "08-deep-solve-optimize-adopt#optimize";
/// Design Paths: the Paths view, its gallery and its window.
pub const DESIGN_PATHS: &str = "31-design-paths";
/// The tier table and its columns.
pub const TIER_TABLE: &str = "03-loading-and-tier-list#reading-the-tier-table";
/// The Design Settings panel above the tier table.
pub const DESIGN_SETTINGS: &str = "06-materials-and-refractive-index#ri-override-vs-material";
/// The gear change dialog: how positions are renumbered and rounded.
pub const GEAR_REMAP: &str = "34-girdle-size-targets-and-relations#changing-the-gear";
/// The Solid viewport.
pub const SOLID_VIEW: &str = "13-solid-inspection-view#view-choices-and-combinations";
/// The Diagram view.
pub const DIAGRAM_VIEW: &str = "13-solid-inspection-view#diagram-view";
/// The Design picture.
pub const LIVE_RENDER: &str = "02-catalogue-and-viewing#the-picture-of-the-stone";
/// The side panel's Stone tab: material, preview, stone width, material effects.
pub const STONE_TAB: &str = "33-the-side-panel#the-stone-tab";
/// The side panel's Lighting tab.
pub const LIGHTING_TAB: &str = "33-the-side-panel#the-lighting-tab";
/// The side panel's Render tab: quality, compute, output defaults, thumbnails.
pub const RENDER_OUTPUT_TAB: &str = "33-the-side-panel#the-render-tab";
/// The Retarget dialog.
pub const RETARGET: &str = "35-retargeting-a-design";
/// The before/after Compare window.
pub const COMPARE: &str = "14-retarget-snapshot-compare-tilt-curves#visual-beforeafter-comparison";
/// The material editor.
pub const MATERIAL_EDITOR: &str = "29-custom-materials-and-color-patterns#custom-materials";
/// The export dialog. (Named `EXPORT_DIALOG`: `export` is a Slint keyword and cannot be a
/// property name on the Slint side.)
pub const EXPORT_DIALOG: &str = "09-rendering-and-export#opening-the-export-dialog";
/// The Rough Planner window.
pub const ROUGH_PLANNER: &str = "15-planning-a-rough";
/// The Preferences dialog.
pub const PREFERENCES: &str = "17-preferences-and-accessibility";
/// Cutting mode.
pub const CUTTING_MODE: &str = "20-cutting-mode";
/// Angle sweeps.
pub const SWEEP: &str = "21-angle-sweeps";
/// Undo, redo and the history.
pub const HISTORY: &str = "18-history-and-variants";
/// The command palette.
pub const COMMAND_PALETTE: &str = "19-command-palette-and-keyboard";
/// Deep Solve.
pub const DEEP_SOLVE: &str = "08-deep-solve-optimize-adopt#deep-solve";
/// The tilt chart.
pub const TILT_CURVES: &str = "32-how-the-figures-are-measured#reading-the-tilt-chart";
/// Setting up a remote worker.
pub const REMOTE_WORKER: &str = "10-remote-worker-setup";
/// The New Design dialog.
pub const NEW_DESIGN: &str = "07-new-design-worked-example#step-1-the-new-design-dialog";
/// The Import panel. (Named `IMPORT_DESIGNS`: `import` is a Slint keyword.)
pub const IMPORT_DESIGNS: &str = "01-getting-started#bringing-your-own-designs-in";
/// The Edit as Text window.
pub const EDIT_AS_TEXT: &str = "11-saving-and-file-formats#editing-the-instructions-as-text";
/// The tutorial browser and the guide panel.
pub const TUTORIALS: &str = "22-tutorials";
/// Anchors: the tier that fixes a block's size.
pub const ANCHORS: &str = "03-loading-and-tier-list#anchors-and-blocks";
/// What the library keeps about a design: previews, tilt curves, details.
pub const LIBRARY_DETAILS: &str = "02-catalogue-and-viewing#selecting-and-inspecting-a-design";
/// The overall Good / Check / Problem verdict in the status strip.
pub const VERDICT: &str = "05-solving#the-overall-verdict";
/// The editor's command bar: New, Open, Solve, Export and the other buttons.
pub const COMMAND_BAR: &str = "03-loading-and-tier-list#the-editors-toolbar";
/// The status strip under the editor: solver state, warnings, Details.
pub const STATUS_STRIP: &str = "05-solving#reading-the-status-strip-after-solve";
/// The library list and the search row above it.
pub const LIBRARY: &str = "02-catalogue-and-viewing#searching-and-filtering";
/// The Advanced Filters panel of the library.
pub const FILTERS: &str = "02-catalogue-and-viewing#advanced-filters-panel";
/// The editor's empty state: the four ways to start.
pub const EMPTY_STATE: &str = "01-getting-started#starting-from-nothing-the-empty-state";
/// The Cutting Instructions place.
pub const CUTTING_TABLE: &str = "02-catalogue-and-viewing#the-cutting-instructions-place";
/// The Simple / Advanced switch.
pub const SIMPLE_ADVANCED: &str = "17-preferences-and-accessibility#simple-and-advanced";
/// The keyboard shortcuts.
pub const SHORTCUTS: &str = "appendix-b-keyboard-shortcuts";
/// The glossary.
pub const GLOSSARY: &str = "appendix-a-glossary";
/// The Render Jobs window.
pub const RENDER_JOBS: &str = "23-render-jobs";
/// The Stone tab's Crystal Axis section: As Material, Set for This Stone, presets, Second Axis.
pub const CRYSTAL_AXIS_STONE: &str = "25-crystal-axis#the-stone-tab";
/// The Rough Planner's Crystal Axis panel and the orientation rule under it.
pub const CRYSTAL_AXIS_ROUGH: &str = "25-crystal-axis#the-axis-of-the-rough";
/// The materials chapter: the built-in table, refractive index and the Material Reference.
pub const MATERIALS: &str = "06-materials-and-refractive-index";
/// How the figures (Brilliance, Fire, Scintillation and the zones) are measured.
pub const FACE_UP_FIGURES: &str = "32-how-the-figures-are-measured";

/// Every named topic: its name (the Slint property is the same name in lower case with
/// hyphens, `TIER_FORM` is `HelpTopics.tier-form`) and its id.
pub const TOPICS: &[(&str, &str)] = &[
    ("CONTENTS", CONTENTS),
    ("TIER_FORM", TIER_FORM),
    ("CONCAVE_TIER", CONCAVE_TIER),
    ("PREFORM_TAB", PREFORM_TAB),
    ("OPTIMIZE_TAB", OPTIMIZE_TAB),
    ("DESIGN_PATHS", DESIGN_PATHS),
    ("TIER_TABLE", TIER_TABLE),
    ("DESIGN_SETTINGS", DESIGN_SETTINGS),
    ("GEAR_REMAP", GEAR_REMAP),
    ("SOLID_VIEW", SOLID_VIEW),
    ("DIAGRAM_VIEW", DIAGRAM_VIEW),
    ("LIVE_RENDER", LIVE_RENDER),
    ("STONE_TAB", STONE_TAB),
    ("LIGHTING_TAB", LIGHTING_TAB),
    ("RENDER_OUTPUT_TAB", RENDER_OUTPUT_TAB),
    ("RETARGET", RETARGET),
    ("COMPARE", COMPARE),
    ("MATERIAL_EDITOR", MATERIAL_EDITOR),
    ("EXPORT_DIALOG", EXPORT_DIALOG),
    ("ROUGH_PLANNER", ROUGH_PLANNER),
    ("PREFERENCES", PREFERENCES),
    ("CUTTING_MODE", CUTTING_MODE),
    ("SWEEP", SWEEP),
    ("HISTORY", HISTORY),
    ("COMMAND_PALETTE", COMMAND_PALETTE),
    ("DEEP_SOLVE", DEEP_SOLVE),
    ("TILT_CURVES", TILT_CURVES),
    ("REMOTE_WORKER", REMOTE_WORKER),
    ("NEW_DESIGN", NEW_DESIGN),
    ("IMPORT_DESIGNS", IMPORT_DESIGNS),
    ("EDIT_AS_TEXT", EDIT_AS_TEXT),
    ("TUTORIALS", TUTORIALS),
    ("ANCHORS", ANCHORS),
    ("LIBRARY_DETAILS", LIBRARY_DETAILS),
    ("VERDICT", VERDICT),
    ("COMMAND_BAR", COMMAND_BAR),
    ("STATUS_STRIP", STATUS_STRIP),
    ("LIBRARY", LIBRARY),
    ("FILTERS", FILTERS),
    ("EMPTY_STATE", EMPTY_STATE),
    ("CUTTING_TABLE", CUTTING_TABLE),
    ("SIMPLE_ADVANCED", SIMPLE_ADVANCED),
    ("SHORTCUTS", SHORTCUTS),
    ("GLOSSARY", GLOSSARY),
    ("RENDER_JOBS", RENDER_JOBS),
    ("CRYSTAL_AXIS_STONE", CRYSTAL_AXIS_STONE),
    ("CRYSTAL_AXIS_ROUGH", CRYSTAL_AXIS_ROUGH),
    ("MATERIALS", MATERIALS),
    ("FACE_UP_FIGURES", FACE_UP_FIGURES),
];

/// The id of the named topic, e.g. `topic_id("TIER_FORM")`.
#[must_use]
pub fn topic_id(name: &str) -> Option<&'static str> {
    TOPICS
        .iter()
        .find(|(topic, _)| *topic == name)
        .map(|&(_, id)| id)
}

/// Where a topic id points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    /// The index of the chapter in [`manual::chapters`].
    pub chapter: usize,
    /// The index of the section in that chapter; `0` is the chapter's own title.
    pub section: usize,
    /// `false` when the id named a section the chapter does not have, so the target is the
    /// top of the chapter instead.
    pub exact: bool,
}

/// Splits `"chapter#anchor"` into its parts. A trailing `.md` on the chapter is dropped,
/// so a link written for the plain files (`04-editing-tiers.md#the-tier-form`) works too.
#[must_use]
pub fn split_topic(id: &str) -> (&str, Option<&str>) {
    let (chapter, fragment) = id
        .split_once('#')
        .map_or((id, None), |(chapter, fragment)| (chapter, Some(fragment)));
    let chapter = chapter.trim();
    (
        chapter.strip_suffix(".md").unwrap_or(chapter),
        fragment
            .map(str::trim)
            .filter(|fragment| !fragment.is_empty()),
    )
}

/// Resolves a topic id against the embedded manual. `None` when the chapter is unknown.
#[must_use]
pub fn resolve(id: &str) -> Option<Target> {
    resolve_in(manual::chapters(), id)
}

/// [`resolve`] against any list of chapters.
#[must_use]
pub fn resolve_in(chapters: &[ManualChapter], id: &str) -> Option<Target> {
    let (stem, fragment) = split_topic(id);
    let (chapter, entry) = chapters
        .iter()
        .enumerate()
        .find(|(_, entry)| entry.stem == stem)?;
    let Some(fragment) = fragment else {
        return Some(Target {
            chapter,
            section: 0,
            exact: true,
        });
    };
    let found = entry.parsed.section_by_slug(fragment);
    Some(Target {
        chapter,
        section: found.unwrap_or(0),
        exact: found.is_some(),
    })
}

/// What a link inside the manual points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    /// Another place in the manual (a topic id).
    Topic(String),
    /// A web address to hand to the browser.
    External(String),
    /// Anything else, which the viewer does not open.
    Unsupported,
}

/// Classifies a link clicked in the chapter `current_stem`.
/// The manual is one flat folder. The viewer reports unsupported links and keeps the page.
#[must_use]
pub fn classify_link(link: &str, current_stem: &str) -> Link {
    let link = link.trim();
    if link.starts_with("http://") || link.starts_with("https://") {
        Link::External(link.to_owned())
    } else if let Some(fragment) = link.strip_prefix('#') {
        Link::Topic(format!("{current_stem}#{fragment}"))
    } else if link.is_empty() || link.contains([':', '/', '\\']) {
        Link::Unsupported
    } else {
        Link::Topic(link.to_owned())
    }
}

#[cfg(test)]
pub(super) fn outside_code_spans(text: &str) -> impl Iterator<Item = &str> {
    let mut remaining = Some(text);
    std::iter::from_fn(move || {
        let source = remaining.take()?;
        let mut after = source;
        while let Some(open) = after.find('`') {
            let span = &after[open..];
            let after_open = span.trim_start_matches('`');
            let ticks = span.len() - after_open.len();
            after = after_open;
            let mut inside = after_open;
            while let Some(close) = inside.find('`') {
                let run = &inside[close..];
                inside = run.trim_start_matches('`');
                if run.len() - inside.len() == ticks {
                    remaining = Some(inside);
                    return Some(&source[..source.len() - span.len()]);
                }
            }
        }
        Some(source)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_test_support::app_source;
    use pleochroma_editor::help::markdown::BlockKind;
    use pleochroma_rules::SourceText;

    /// The Slint side of the registry, which must list the same ids.
    const SLINT: &str = include_str!("../../../ui/models/help.slint");

    #[test]
    fn every_named_topic_resolves_exactly_against_the_embedded_manual() {
        for (name, id) in TOPICS {
            let target = resolve(id).unwrap_or_else(|| panic!("{name}: no chapter for {id:?}"));
            assert!(
                target.exact,
                "{name}: the chapter has no section for {id:?}; was a heading renamed?"
            );
        }
    }

    #[test]
    fn topic_names_and_ids_are_unique() {
        let mut names: Vec<&str> = TOPICS.iter().map(|(name, _)| *name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), TOPICS.len());
        assert_eq!(topic_id("TIER_FORM"), Some(TIER_FORM));
        assert_eq!(topic_id("NO_SUCH_TOPIC"), None);
        assert_eq!(topic_id("SOLVE"), None);
        assert_eq!(topic_id("SAVING"), None);
        assert_eq!(topic_id("PARAMETERS_DOCK"), None);
        assert_eq!(topic_id("COORDINATOR"), None);
        assert_eq!(topic_id("PAIRING_LINK"), None);
        assert_eq!(topic_id("DEEP_SOLVE"), Some(DEEP_SOLVE));
    }

    /// The "?" of the export dialog opens a section that begins with the way to the dialog.
    #[test]
    fn the_export_dialog_help_starts_with_how_to_open_it() {
        let target = resolve(EXPORT_DIALOG).expect("the topic resolves");
        assert!(target.exact);
        let chapter = &manual::chapters()[target.chapter].parsed;
        let body = chapter.section_body(target.section);
        let first = body.first().expect("the section has a text");
        assert_eq!(first.kind, BlockKind::Paragraph);
        assert!(
            first.text.contains("**Export High-Resolution Render**"),
            "{}",
            first.text
        );
        let figures = body
            .iter()
            .filter(|block| block.kind == BlockKind::Figure)
            .count();
        assert_eq!(figures, 1);
        for start in ["**Remembered settings.**", "**Which material.**"] {
            let found = body
                .iter()
                .filter(|block| block.text.starts_with(start))
                .count();
            assert_eq!(found, 1, "{start}");
        }
        assert_eq!(
            chapter.sections[target.section + 1].title,
            "Choose the Renderer"
        );
    }

    #[test]
    fn the_slint_topic_list_matches_the_registry() {
        for (name, id) in TOPICS {
            let property = name.to_lowercase().replace('_', "-");
            let line = format!("out property <string> {property}: \"{id}\";");
            assert!(
                SLINT.contains(&line),
                "ui/models/help.slint is missing or differs: {line}"
            );
        }
        // Count only inside `HelpTopics`: `HelpModel` below it has `in-out property <string>`
        // fields (`search_text`, `glossary_query`) that also contain the substring
        // `out property <string> ` and are not topics.
        let block = SLINT
            .split_once("export global HelpTopics {")
            .map(|(_, rest)| rest)
            .and_then(|rest| rest.split_once("\n}"))
            .map(|(block, _)| block)
            .expect("ui/models/help.slint has an `export global HelpTopics` block");
        let declared = block.matches("out property <string> ").count();
        assert_eq!(
            declared,
            TOPICS.len(),
            "HelpTopics in ui/models/help.slint lists a topic the registry does not"
        );
    }

    fn topic_literals(source: &SourceText, stems: &[&str]) -> Vec<usize> {
        source
            .literals()
            .into_iter()
            .filter(|literal| {
                let text = literal.text.as_str();
                let stem = text.split_once('#').map_or(text, |(stem, _)| stem);
                stems.contains(&stem)
            })
            .map(|literal| literal.line)
            .collect()
    }

    #[test]
    fn no_panel_writes_a_topic_id_by_hand() {
        let examples: &[(&str, &[usize])] = &[
            (r#"topic: "05-solving#x";"#, &[1]),
            (r#"topic: "05-solving";"#, &[1]),
            (r#"text: "05-solving is a chapter";"#, &[]),
            (r#"// "05-solving""#, &[]),
            ("topic: HelpTopics.verdict;", &[]),
        ];
        for &(text, lines) in examples {
            let sample =
                SourceText::new("example.slint", text).unwrap_or_else(|| panic!("read {text:?}"));
            assert_eq!(topic_literals(&sample, &["05-solving"]), lines, "{text}");
        }

        let stems: Vec<_> = manual::CHAPTERS
            .iter()
            .map(|chapter| chapter.stem)
            .filter(|&stem| stem != manual::CONTENTS_STEM)
            .collect();
        let sources = app_source::sources("ui", "slint");
        let panels = sources
            .iter()
            .filter(|source| source.path() != "ui/models/help.slint");
        assert!(panels.clone().count() > 50, "read too few Slint sources");
        let breaches: Vec<_> = panels
            .flat_map(|source| {
                topic_literals(source, &stems)
                    .into_iter()
                    .map(move |line| format!("{}:{line}", source.path()))
            })
            .collect();
        assert!(
            breaches.is_empty(),
            "Use HelpTopics at the following locations:\n{}",
            breaches.join("\n")
        );

        for (path, binding) in [
            (
                "ui/components/material_reference/detail_page.slint",
                "topic: HelpTopics.materials;",
            ),
            (
                "ui/components/material_reference/ref_table.slint",
                "topic: HelpTopics.materials;",
            ),
            (
                "ui/components/gem_viewport/figures_help.slint",
                "HelpModel.open_topic(HelpTopics.face-up-figures);",
            ),
        ] {
            let source = sources
                .iter()
                .find(|source| source.path() == path)
                .unwrap_or_else(|| panic!("missing {path}"));
            let code: String = source.code().split_whitespace().collect();
            let compact_binding: String = binding.split_whitespace().collect();
            assert!(code.contains(&compact_binding), "{path}: missing {binding}");
        }
    }

    #[test]
    fn topic_ids_split_at_the_anchor_and_drop_the_md_suffix() {
        assert_eq!(split_topic("04-editing-tiers"), ("04-editing-tiers", None));
        assert_eq!(
            split_topic("04-editing-tiers.md#the-tier-form"),
            ("04-editing-tiers", Some("the-tier-form"))
        );
        assert_eq!(split_topic(" a# "), ("a", None));
    }

    #[test]
    fn resolving_is_lenient_about_unknown_anchors_but_not_chapters() {
        let top = resolve("04-editing-tiers").expect("the chapter exists");
        assert_eq!((top.section, top.exact), (0, true));
        let missing = resolve("04-editing-tiers#no-such-section").expect("the chapter exists");
        assert_eq!(
            (missing.chapter, missing.section, missing.exact),
            (top.chapter, 0, false)
        );
        let with_suffix = resolve("04-editing-tiers.md#the-tier-form").expect("resolves");
        assert!(with_suffix.exact && with_suffix.section > 0);
        assert_eq!(resolve("99-no-such-chapter"), None);
        assert_eq!(resolve(""), None);
    }

    #[test]
    fn the_current_row_of_the_chapter_list_is_the_topic() {
        let target = resolve(STATUS_STRIP).expect("the chapter exists");
        let rows = manual::nav_rows(manual::chapters(), target.chapter, target.section);
        let current: Vec<&str> = rows
            .iter()
            .filter(|row| row.current)
            .map(|row| row.topic.as_str())
            .collect();
        assert_eq!(current, [STATUS_STRIP]);
        assert_eq!(rows.iter().filter(|row| row.open).count(), 1);
    }

    #[test]
    fn the_contents_page_is_the_first_chapter() {
        let contents = resolve(CONTENTS).expect("the contents page exists");
        assert_eq!(contents.chapter, 0);
    }

    /// The "?" of the Retarget dialog opens the chapter that explains it, and only that
    /// chapter does.
    #[test]
    fn the_retarget_help_opens_the_full_text() {
        let target = resolve(RETARGET).expect("a chapter");
        let titles = |chapter: &ManualChapter| {
            chapter
                .parsed
                .sections
                .iter()
                .any(|section| section.title == "The Verdict: Valid or Not Valid")
        };
        let chapter_of = |stem: &str| {
            manual::chapters()
                .iter()
                .find(|chapter| chapter.stem == stem)
                .expect("an embedded chapter")
        };
        assert!(titles(&manual::chapters()[target.chapter]));
        assert!(!titles(chapter_of("14-retarget-snapshot-compare-tilt-curves")));
        assert!(!titles(chapter_of("06-materials-and-refractive-index")));
        assert!(target.exact);
        assert_eq!(target.section, 0);
    }

    /// The section the "?" of the Design Settings panel opens holds the three paragraphs about
    /// that panel, each as a block of its own.
    #[test]
    fn the_design_settings_help_holds_its_own_paragraphs() {
        let target = resolve(DESIGN_SETTINGS).expect("the topic resolves");
        let chapter = &manual::chapters()[target.chapter].parsed;
        let body = chapter.section_body(target.section);
        assert!(target.exact);
        for start in [
            "**Simple and Advanced.**",
            "**Export agrees with the on-screen figure.**",
            "**Limitation.**",
        ] {
            let count = body
                .iter()
                .filter(|block| {
                    block.kind == BlockKind::Paragraph
                        && block.indent == 0
                        && block.text.starts_with(start)
                })
                .count();
            assert_eq!(count, 1, "{start}");
        }
        let joined = "(Chapter 9). **Simple and Advanced.**";
        assert!(
            !chapter
                .blocks
                .iter()
                .any(|block| block.text.contains(joined))
        );
    }

    fn link_targets(text: &str) -> Vec<&str> {
        outside_code_spans(text)
            .flat_map(|part| part.split("](").skip(1))
            .filter_map(|part| part.split_once(')').map(|(target, _)| target))
            .collect()
    }

    #[test]
    fn link_targets_skip_code_spans_and_incomplete_links() {
        assert_eq!(link_targets("a [x](y) `[c](d)` [e](f)"), ["y", "f"]);
        assert_eq!(link_targets("`` `[c](d)` `` [e](f)"), ["f"]);
        assert_eq!(link_targets("no link"), [] as [&str; 0]);
        assert_eq!(link_targets("[open]("), [] as [&str; 0]);
    }

    #[test]
    fn every_link_of_the_manual_opens_in_the_help_window() {
        let mut count = 0;
        let mut broken = Vec::new();
        for chapter in manual::chapters() {
            for block in &chapter.parsed.blocks {
                let texts = match block.kind {
                    BlockKind::Paragraph | BlockKind::ListItem | BlockKind::Quote => {
                        std::slice::from_ref(&block.text)
                    }
                    BlockKind::TableRow => block.cells.as_slice(),
                    _ => continue,
                };
                for text in texts {
                    for target in link_targets(text) {
                        count += 1;
                        let opens = match classify_link(target, chapter.stem) {
                            Link::External(_) => true,
                            Link::Topic(id) => resolve(&id).is_some_and(|target| target.exact),
                            Link::Unsupported => false,
                        };
                        if !opens {
                            broken.push(format!("{}: {target}", chapter.stem));
                        }
                    }
                }
            }
        }
        assert!(count > 30, "read only {count} manual links");
        assert!(broken.is_empty(), "{}", broken.join("\n"));
    }

    #[test]
    fn a_link_with_a_folder_is_refused() {
        for (link, expected) in [
            ("https://a.b", Link::External("https://a.b".to_owned())),
            ("http://a.b", Link::External("http://a.b".to_owned())),
            ("#x", Link::Topic("05-solving#x".to_owned())),
            ("", Link::Unsupported),
            ("mailto:a", Link::Unsupported),
            ("../settings.md", Link::Unsupported),
            ("docs/x.md", Link::Unsupported),
            ("docs\\x.md", Link::Unsupported),
            (
                "17-preferences-and-accessibility",
                Link::Topic("17-preferences-and-accessibility".to_owned()),
            ),
            (
                "05-solving.md#what-solve-does",
                Link::Topic("05-solving.md#what-solve-does".to_owned()),
            ),
        ] {
            assert_eq!(classify_link(link, "05-solving"), expected, "{link:?}");
        }
    }

    #[test]
    fn links_are_classified_by_where_they_point() {
        assert_eq!(
            classify_link("05-solving.md#what-solve-does", "README"),
            Link::Topic("05-solving.md#what-solve-does".to_owned())
        );
        assert_eq!(
            classify_link("#next-steps", "05-solving"),
            Link::Topic("05-solving#next-steps".to_owned())
        );
        assert_eq!(
            classify_link(" https://example.com/a?b=1 ", "README"),
            Link::External("https://example.com/a?b=1".to_owned())
        );
        assert_eq!(
            classify_link("05-solving.md", "README"),
            Link::Topic("05-solving.md".to_owned())
        );
        assert_eq!(
            classify_link("https://a.b/c/d", "README"),
            Link::External("https://a.b/c/d".to_owned())
        );
        assert_eq!(
            classify_link("#a/b", "README"),
            Link::Topic("README#a/b".to_owned())
        );
        for refused in [
            "",
            "mailto:a@b.c",
            "file:///C:/x",
            "ms-settings:network",
            "../settings.md",
            "..\\settings.md",
            "img/x.md",
            "./05-solving.md",
        ] {
            assert_eq!(
                classify_link(refused, "README"),
                Link::Unsupported,
                "{refused}"
            );
        }
    }
}
