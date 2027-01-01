//! Web overlays for the two render jobs lessons, on the browser's own queue.
//!
//! The browser adds a still picture from File > Export PNG, keeps the jobs on this device and
//! renders them in the open tab. It has no tilt video jobs, no job scripts and no other place to
//! render, so those lines are reworded or dropped and the two script steps are omitted. A
//! finished picture is downloaded.

use super::overlay::{GuideOverlay, StepOverlay};
use crate::guide::Group;

/// The overlays of this file.
pub(super) fn overlays() -> Vec<GuideOverlay> {
    vec![render_jobs(), render_jobs_queue()]
}

/// The desktop's way to the export dialog.
const DESKTOP_EXPORT: &str = "Click [[Export]] at the top right of the picture, then choose [[Picture...]] in its menu.";

/// The browser's way to the export dialog.
const WEB_EXPORT: &str = "Choose [[File]] > [[Export PNG...]] in the menu bar.";

/// The "open the Render Jobs window" step both lessons share. The header's button names the
/// waiting jobs, and File > Render Jobs... is a file operation in the browser's menu bar.
fn jobs_window() -> StepOverlay {
    StepOverlay::of("Open the Render Jobs window")
        .line(
            "Every job you add waits in the Render Jobs window. It opens over the picture, beside this panel.",
            "Every job you add waits in the Render Jobs window. It opens over the page; this panel stays beside it.",
        )
        .drop_line("Close the export dialog with its Close button if it is still open.")
        .line(
            "Click the [[Jobs]] button at the top of the window. It reads Jobs: 1 waiting. The [[Render Jobs...]] command in [[File]] and in the picture's [[Export]] menu opens the same window.",
            "Click [[Jobs: 1 waiting]] at the top of the window; with more jobs in the list the button counts them. [[File]] > [[Render Jobs...]] opens the same window.",
        )
        // The browser's Jobs list is a card over the page with a heading, not a window.
        .line(
            "A window titled Render Jobs lists your picture with the state Queued.",
            "A dialog titled Render Jobs lists your picture with the state Queued.",
        )
        .line(
            "The Jobs button shows only while a job is waiting or running. The list is kept in your library, so the jobs are still there the next time you start the program.",
            "The button shows while a job is waiting, running or paused. The list is kept in this browser, so the jobs are still there after the page is loaded again.",
        )
        .allow_add(&[Group::FileOps])
}

fn render_jobs() -> GuideOverlay {
    GuideOverlay::new("output-render-jobs")
        .step(
            StepOverlay::of("Render now or render later")
                .line(
                    "A render job is a picture that waits in a list until you start it, so you can keep working, or leave the program rendering overnight.",
                    "A render job is a picture that waits in a list until you start it, so you can keep working and render it later.",
                )
                .line(
                    "Start Export in the export dialog renders at once. Add to Queue next to it saves the same settings as a job and renders nothing yet.",
                    "Export in the export dialog renders at once. Add to Queue next to it saves the same settings as a job and renders nothing yet.",
                )
                .drop_line("The same button sits in the Export Tilt Video section of the Tilt Performance dialog.")
                .line(
                    "One job renders at a time. The queue never starts by itself, not even when the program starts.",
                    "One job renders at a time. The queue never starts by itself, not even when the page is loaded again.",
                ),
        )
        .step(
            StepOverlay::of("Open the export dialog")
                .line(
                    "The export dialog holds every setting of a picture: the folder and name, the size and the samples. A job renders the finished stone under the lighting and material you see in the picture.",
                    "The export dialog holds the settings of a picture: the size, the samples and the color space. A job renders the finished stone under the lighting and material you see in the picture.",
                )
                .line(DESKTOP_EXPORT, WEB_EXPORT)
                .line(
                    "The Export High-Resolution Render dialog opens, with Close, Add to Queue and Start Export at the bottom.",
                    "The Export PNG dialog opens, with Close, Add to Queue and Export at the bottom.",
                )
                .line(
                    "Set it up as you would for an export: the size, the sample count and, in the Advanced interface, the color space and where to render. A job freezes them.",
                    "Set it up as you would for an export: the size, the samples and the color space. A job freezes them.",
                )
                .highlight("export_menu"),
        )
        .step(
            StepOverlay::of("Add it to the queue")
                .line(
                    "Click [[Add to Queue]], not Start Export.",
                    "Click [[Add to Queue]], not Export.",
                )
                .line(
                    "The file name is worked out now, from the folder and the name template, and a date or time in the template is the time of Add to Queue. If a picture with that name exists when the job runs, (2) is added to the name. With saved lighting ticked under Also Render With Saved Lighting, each picture becomes a job of its own.",
                    "The file name is worked out now, and a job with the same name as one in the list gets (2) added to it. The browser downloads the picture once the job has rendered it.",
                ),
        )
        .step(jobs_window())
        .step(read_the_queue())
}

/// The closing reading step of the first lesson, over the browser's rows and row menu.
fn read_the_queue() -> StepOverlay {
    StepOverlay::of("Read the queue")
        .line(
            "A row shows the job's number, its name, a badge for where it renders (Local Only, Remote Only or [[Local + Remote]]) and a badge for its state, then what it renders and its progress. The states are Queued, Running, Paused, Done, Failed and Cancelled.",
            "A row shows the job's number, its name and its state, then what it renders and its progress. The states are Queued, Running, Paused, Done, Failed and Cancelled.",
        )
        .line(
            "Under each row are the buttons that make sense for the job's state: Pause, Resume, Show or [[Restart]], Cancel while it renders, and [[Edit...]] for a job that is not rendering. Edit... changes the job's size, quality, compute, material and output.",
            "Under each row are the buttons that make sense for the job's state: Pause, Resume or [[Restart]], Cancel while it renders, and the ... button.",
        )
        .line(
            "The ... button at the end of the row opens a menu with the rest: Run Next, Move Up, Move Down, Duplicate, Copy to Materials..., Load Job View, and [[Restart]], Cancel and [[Delete]] when they are not already on the row. Only the entries that fit the job's state are listed.",
            "The ... button at the end of the row opens a menu with the rest: Run Next, Move Up, Move Down, [[Duplicate]], Copy to Materials, Edit..., Update from View, Load View, Restart, Cancel Job and Delete. An entry that does not fit the job's state is dimmed.",
        )
        .drop_line("Compute, at the top of the window, sets where every waiting, paused or failed job renders: Local Only, Remote Only or [[Local + Remote]]. Ray-Traced jobs always stay on this computer.")
        .line(
            "[[Delete]] and [[Clear Finished]] remove only the list entry. The pictures and videos they wrote stay on disk.",
            "[[Clear Finished]] and the row menu's Delete remove only the list entry. A picture your browser has downloaded stays where it is.",
        )
        .line(
            "The next lesson starts the queue, pauses it and exports it as a script. Every control is unlocked again.",
            "The next lesson starts the queue, pauses it and puts the job back in line. Every control is unlocked again.",
        )
}

fn render_jobs_queue() -> GuideOverlay {
    GuideOverlay::new("output-render-jobs-queue")
        .summary("Start the queue, pause it early and put the job back in line.")
        .step(
            StepOverlay::of("Queue a picture")
                .line(DESKTOP_EXPORT, WEB_EXPORT)
                .drop_line("Close the export dialog.")
                .line(
                    "A picture is rendered as a whole, so a small size and a low sample count in the export dialog make a job that starts and stops quickly while you try the buttons.",
                    "A picture is rendered as a whole. A larger size or more samples give you more time to try the buttons before it has finished.",
                )
                .highlight("add_to_queue_button"),
        )
        .step(jobs_window())
        .step(StepOverlay::of("Start the queue").line(
            "Stop After This Job, next to it while a job renders, lets the running job finish and then stops the queue. While a picture or a video from its own dialog is rendering, Start Queue is dimmed: one export runs at a time.",
            "Stop After This Job, next to it while a job renders, lets the running job finish and then stops the queue. While Export PNG is rendering a picture, the job waits for it: one picture renders at a time. The queue runs in this tab, so leave it open.",
        ))
        .step(StepOverlay::of("Pause the queue").line(
            "Click [[Pause Queue]].",
            "Click [[Pause Queue]]. If nothing is rendering any more, click [[Restart]] or [[Resume]] on the job's row, then [[Start Queue]], and pause it then.",
        ))
        .step(what_pausing_keeps())
        .omit("Export a script")
        .omit("Run the script elsewhere")
}

/// The closing reading step of the second lesson: what the browser's queue keeps.
fn what_pausing_keeps() -> StepOverlay {
    StepOverlay::of("What pausing keeps")
        .line("Pausing works frame by frame.", "A paused still starts over.")
        .line(
            "A tilt video keeps every frame it finished. Resume continues with the first missing frame, in the same folder, and the video file is made once all frames are there.",
            "[[Stop After This Job]], beside Pause Queue while a job renders, lets that job finish and then stops the queue.",
        )
        .line(
            "A paused video keeps its frames on disk until it is finished or you delete the folder. At large sizes that can be many gigabytes.",
            "[[Clear Finished]] takes the Done and Cancelled jobs off the list. Pictures your browser has downloaded stay where they are.",
        )
        .line(
            "If you close the program while a job renders, it asks first. If you go on, the job waits as Paused and the queue is stopped.",
            "If you close or reload the tab while a job renders, the job waits as Paused when you come back and the queue is stopped. Nothing is downloaded by itself.",
        )
        .line(
            "Restart throws the finished frames of a video away and starts at frame one.",
            "Restart renders a finished or cancelled job again from the beginning. After Finish every control is unlocked again.",
        )
}
