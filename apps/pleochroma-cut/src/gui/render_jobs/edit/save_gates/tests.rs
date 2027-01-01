use super::{Armed, Blocker, Press, RunKey, SaveAction, SaveFacts, SaveGates, long_run_note};
use crate::gui::render_jobs::edit::fixtures::{Sweep, video};
use pleochroma_render_jobs::{JobKind, RenderJobFile};

/// A dialog nothing blocks, with the edit flag given.
fn open(edited: bool) -> SaveFacts {
    SaveFacts {
        edited,
        blocker: None,
        run: None,
        armed: None,
    }
}

/// A queued tilt video over `axes` from `start` to `end` by `step` degrees.
fn video_job(axes: &[u32], start: f64, end: f64, step: f64) -> RenderJobFile {
    video(Sweep {
        axes: axes.to_vec(),
        start,
        end,
        step,
    })
}

/// The save facts of `job` with the edit flag and arming given.
fn facts(job: &RenderJobFile, edited: bool, armed: Option<Armed>) -> SaveFacts {
    SaveFacts {
        edited,
        blocker: None,
        run: RunKey::of(job),
        armed,
    }
}

/// Save as New Job works on an unchanged job, Save Changes does not.
#[test]
fn save_as_new_does_not_need_an_edit_but_save_changes_does() {
    assert_eq!(
        open(false).gates(),
        SaveGates {
            save: false,
            save_as_new: true
        }
    );
    assert_eq!(
        open(true).gates(),
        SaveGates {
            save: true,
            save_as_new: true
        }
    );
}

/// Every condition that stops Save Changes stops Save as New Job too.
#[test]
fn save_as_new_stops_for_every_blocker_that_stops_save_changes() {
    let blockers = [
        Blocker::Saving,
        Blocker::Refused,
        Blocker::Measuring,
        Blocker::MaterialBlocked,
        Blocker::HdrChecking,
    ]
    .map(|blocker| SaveFacts {
        blocker: Some(blocker),
        ..open(true)
    });
    for facts in blockers {
        assert_eq!(
            facts.gates(),
            SaveGates {
                save: false,
                save_as_new: false
            },
            "{facts:?}"
        );
    }
}

/// A tilt video above the direct export's confirmation threshold (2000 frames) is neither queued
/// nor written by the first press. The first press of Save Changes or Save as New Job only
/// confirms that action for the exact settings; the same action pressed again saves; the other
/// action needs its own confirmation; and the confirmation is used once.
#[test]
fn save_as_new_and_save_require_confirmation_for_a_long_video() {
    let short = video_job(&[0], 0.0, 19.99, 0.01);
    assert_eq!(
        short.frames_total(),
        2000,
        "19.99 degrees by 0.01 is 2,000 frames"
    );
    let short_facts = facts(&short, true, None);
    assert_eq!(short_facts.press(SaveAction::Save), Press::Proceed);
    assert_eq!(short_facts.press(SaveAction::SaveAsNew), Press::Proceed);
    assert!(!short_facts.needs_confirmation(SaveAction::SaveAsNew));
    assert_eq!(long_run_note(&short_facts), "");

    let long = video_job(&[0], 0.0, 20.0, 0.01);
    assert_eq!(
        long.frames_total(),
        2001,
        "20 degrees by 0.01 is 2,001 frames"
    );
    let unarmed = facts(&long, true, None);
    assert_eq!(
        unarmed.gates(),
        SaveGates {
            save: true,
            save_as_new: true
        },
        "both buttons stay pressable so the first press can confirm"
    );
    assert_eq!(unarmed.press(SaveAction::Save), Press::Confirm);
    assert_eq!(unarmed.press(SaveAction::SaveAsNew), Press::Confirm);
    assert!(unarmed.needs_confirmation(SaveAction::Save));
    assert!(unarmed.needs_confirmation(SaveAction::SaveAsNew));
    assert!(
        long_run_note(&unarmed).contains("This is a long run: 2001 frames."),
        "{}",
        long_run_note(&unarmed)
    );

    // The first press arms only the action it came from: its own second press saves, the
    // other button still only confirms.
    let armed_save = SaveFacts {
        armed: unarmed.arming_after(SaveAction::Save),
        ..unarmed.clone()
    };
    assert_eq!(armed_save.press(SaveAction::Save), Press::Proceed);
    assert_eq!(armed_save.press(SaveAction::SaveAsNew), Press::Confirm);
    assert!(long_run_note(&armed_save).contains("press Save Changes again"));
    let armed_new = SaveFacts {
        armed: unarmed.arming_after(SaveAction::SaveAsNew),
        ..unarmed.clone()
    };
    assert_eq!(armed_new.press(SaveAction::SaveAsNew), Press::Proceed);
    assert_eq!(armed_new.press(SaveAction::Save), Press::Confirm);
    assert!(long_run_note(&armed_new).contains("press Save as New Job again"));

    // The unchanged settings keep the arming while the save runs; after it was consumed
    // (armed cleared) the next press asks again.
    assert!(armed_save.settled().is_some());
    let consumed = SaveFacts {
        armed: None,
        ..armed_save
    };
    assert_eq!(consumed.press(SaveAction::Save), Press::Confirm);
    assert_eq!(consumed.press(SaveAction::SaveAsNew), Press::Confirm);

    // A blocker stops the press even on a long video: nothing is armed or saved.
    let blocked = SaveFacts {
        blocker: Some(Blocker::Measuring),
        ..unarmed
    };
    assert_eq!(blocked.press(SaveAction::Save), Press::Refuse);
    assert_eq!(blocked.press(SaveAction::SaveAsNew), Press::Refuse);
    assert_eq!(
        blocked.gates(),
        SaveGates {
            save: false,
            save_as_new: false
        }
    );
    assert_eq!(long_run_note(&blocked), "");
}

/// A confirmation for Save Changes on a long video is bound to the
/// settings it was given for. A changed End angle (20 -> 21 degrees), one more axis, a larger
/// picture or keeping the PNG frames no longer matches the confirmed key: the settled dialog
/// drops the old confirmation and asks for a first press again.
#[test]
fn a_changed_long_video_setting_drops_the_confirmation() {
    let long = video_job(&[0], 0.0, 20.0, 0.01);
    let unarmed = facts(&long, true, None);
    let armed = SaveFacts {
        armed: unarmed.arming_after(SaveAction::Save),
        ..unarmed
    };
    assert_eq!(armed.press(SaveAction::Save), Press::Proceed);

    for other in [
        video_job(&[0], 0.0, 21.0, 0.01),
        video_job(&[0, 2], 0.0, 20.0, 0.01),
    ] {
        let changed = SaveFacts {
            run: RunKey::of(&other),
            ..armed.clone()
        };
        assert_eq!(changed.press(SaveAction::Save), Press::Confirm);
        assert_eq!(changed.press(SaveAction::SaveAsNew), Press::Confirm);
        assert_eq!(
            changed.settled(),
            None,
            "the old settings' confirmation is dropped"
        );
    }
    let mut larger = long.clone();
    larger.scene.width = 128;
    let resized = SaveFacts {
        run: RunKey::of(&larger),
        ..armed.clone()
    };
    assert_eq!(resized.press(SaveAction::Save), Press::Confirm);
    let mut kept = long;
    if let JobKind::TiltVideo(video) = &mut kept.kind {
        video.keep_frames = true;
    }
    let keeping = SaveFacts {
        run: RunKey::of(&kept),
        ..armed
    };
    assert_eq!(keeping.press(SaveAction::Save), Press::Confirm);
    assert_eq!(keeping.settled(), None);
}
