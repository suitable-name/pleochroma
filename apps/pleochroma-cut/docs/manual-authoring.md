# Writing the Pleochroma Manual

Readers use the same chapters in the in-app help window, in the installed
manual folder, and on the website. Write in plain Markdown so each copy carries
the same instructions. The help viewer embeds the chapters from `docs/manual/`.

## Controls and Program Text

Use the words drawn on screen, with the same case and punctuation. Check the
control itself if Rust supplies the text. Spoken labels such as
`accessible-label`, `reader_label`, and `alabel` can use different words.

| Use | Correct | Incorrect |
| --- | --- | --- |
| Bold for a control as drawn | `**Concave Tier**` | `**+ Add Concave Tier**` (spoken label) |
| Bold for a menu path | `**File > Render Jobs...**` | `**File** > **Render Jobs...**` |
| Bold for a lead-in at the start of a paragraph, item, or cell | `**Note.** Save your work.` | `**Note**: Save your work.` |
| Bold for the term in a glossary entry | `**Pavilion** — the part below the girdle.` | `*Pavilion* — the part below the girdle.` |
| Italics for emphasis | `Save the *whole design*.` | `Save the **whole design**.` |
| Straight quotes for exact program text or a manual heading | `"The Overall Verdict"` | `"the overall verdict"` |
| A block quote for exact program text | `> Open in the Manual` | `> Open the Manual` |
| The displayed value or a placeholder in a quote | `"Tier 3 of 9"` or `"Tier ‹number› of ‹count›"` | `"Tier number of count"` |
| A placeholder in a control name or a quote | `‹material›` | `<material>` or `&lt;material&gt;` |
| The word Advanced at or before an Advanced-only control in its section | `In the Advanced interface, choose **Edit as Text...**.` | `Choose **Edit as Text...**.` (with no Advanced in the section) |

A lead-in ends with a period, colon, or question mark inside the bold.
`**Name** — text` and `**Name**: text` both name a control. For wording of your
own that needs emphasis, use italics. Put a blank line before each paragraph
so the help viewer keeps paragraphs separate.

## References and Headings

| Use | Correct | Incorrect |
| --- | --- | --- |
| A chapter and heading | `Chapter 5, "The Overall Verdict"` | `Chapter 5's "The Overall Verdict"` |
| A whole chapter or a group of chapters | `Chapter 5`, `Chapters 4 and 5`, or `Chapters 4 to 6` | `Ch. 5` or `Chapters 4–6` |
| A heading in the same chapter | `see "The Overall Verdict"` | `see "Verdict"` |
| A relative link within the manual folder | `[What Solve Does](05-solving.md#what-solve-does)` | `[Settings](../settings.md)` |
| Headings in Title Case, with short words such as *a*, *of*, *the*, and *to* lowercase inside the heading | `## Reading the Status Strip` | `## Reading The Status Strip` |
| A Markdown image with descriptive alternate text | `![A solved design in the Diagram view](../../../../assets/cad_solved_diagram.png)` | `<!-- figure: solved design -->` |

## Chapters and Pictures

1. Add the numbered Markdown file under `docs/manual/` with a chapter title,
   a **What You Will Do** section, and a **Next Steps** section.
2. Add its `chapter!("file-stem")` entry in reading order to `CHAPTERS` in
   `src/gui/help/manual.rs`. Add its link in the same position in the contents
   list in `docs/manual/README.md`. Make all three changes together.
3. For a picture, add the Markdown image line and put a PNG with the same
   file name in `assets/help/` for the help window. Keep that copy up to 1600
   pixels wide. Add the image line or remove the figure comment.
4. When a heading opened by a **?** button changes, update the topic value in
   `src/gui/help/topics.rs` and `ui/models/help.slint`. Keep the topic name.

Keep every manual file at most 800 lines. To divide a chapter that grew longer, move one
whole subject into a new chapter as in steps 1 and 2, leave one sentence that names the new
chapter, and correct every reference to a heading that moved. Add the pair of chapters to
`a_split_chapter_keeps_its_text` in `tests/manual_split_chapters/mod.rs`.

Keep version numbers, change history, build features, source paths, settings keys, and
photo tools out of the manual.

## Generated Tables

Some tables of the manual are the output of the program. Change the program's data, then paste
the new output.

The five tables of Appendix B are the output of `render_markdown_section` in
`src/gui/editor/shortcuts.rs`. Each stands between a `<!-- SHORTCUTS_...:BEGIN -->` and a
`<!-- SHORTCUTS_...:END -->` line. Change `SHORTCUTS` and paste the output that the test
`appendix_b_generated_blocks_match_the_shortcut_table` prints.

The optics table and the gem data table of Appendix C come from
`pleochroma-cli materials --markdown optics` and `pleochroma-cli materials --markdown gem-data`.
The Color column and the remarks in the cells are written by hand.

## Checks

The `rules` target's manual tests check controls, program text, references,
contents, headings, and names. The seven rules are `manual_name`,
`manual_spoken_name`, `manual_advanced`, `manual_quote`, `manual_reference`,
`manual_heading`, and `retired_name`. The manual has no known breach, so every
breach that a test prints is corrected in the text.

The help module tests check chapter embedding, links, topic ids, and picture
assets. The `manual_guidance_facts` target compares stated behavior with code.
The `doc_facts` target checks this page and the special builds page.
