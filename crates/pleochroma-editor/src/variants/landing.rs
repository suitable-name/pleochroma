//! What the answer of a library action does to the page.
//!
//! A form ends with its action, whatever happened to the design meanwhile. The branch moves only
//! for the design the action was made on, and a save moves it only when it kept the design as it
//! stands. The decision is a [`Landing`]; both apps carry out its [`Landing::steps`] and decide
//! nothing themselves.

use super::{origin::Standing, rows::SavedVariant, texts};

/// How a message is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// The action did what was asked.
    Success,
    /// Something the cutter should know.
    Info,
    /// The action failed.
    Error,
}

/// What happens to the form above the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormEnd {
    /// It stays as it is.
    Keep,
    /// It closes.
    Close,
    /// It stays open and shows the reason.
    Fail(String),
}

/// What the answer of a library action does to the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Landing {
    /// The page's lock is released.
    pub unlock: bool,
    /// What happens to the form.
    pub form: FormEnd,
    /// The variant new saves are made from now.
    pub branch: Option<i64>,
    /// The message, if one is told.
    pub say: Option<(Tone, String)>,
    /// The list is read again.
    pub refresh: bool,
    /// A variant was saved: a lesson may wait for it.
    pub saved: bool,
}

/// One thing an app does for a landing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Release the page's lock.
    Unlock,
    /// New saves are made from this variant.
    Branch(i64),
    /// Close the form.
    CloseForm,
    /// Show the reason in the open form.
    FailForm(String),
    /// Tell the cutter.
    Say(Tone, String),
    /// Read the list again.
    Refresh,
    /// A variant was saved.
    Saved,
}

impl Landing {
    /// The answer of a page that is gone: nothing.
    #[must_use]
    pub const fn nothing() -> Self {
        Self {
            unlock: false,
            form: FormEnd::Keep,
            branch: None,
            say: None,
            refresh: false,
            saved: false,
        }
    }

    /// What to do, in this order: unlock, branch, form, message, refresh, saved.
    ///
    /// A refresh may start the page over, so it comes after the branch and the form.
    /// `form_open` says whether the form of the action is still on screen: a failure whose form
    /// was closed meanwhile is told as a message.
    #[must_use]
    pub fn steps(self, form_open: bool) -> Vec<Step> {
        let mut steps = Vec::new();
        if self.unlock {
            steps.push(Step::Unlock);
        }
        if let Some(id) = self.branch {
            steps.push(Step::Branch(id));
        }
        match self.form {
            FormEnd::Close if form_open => steps.push(Step::CloseForm),
            FormEnd::Fail(reason) if form_open => steps.push(Step::FailForm(reason)),
            FormEnd::Fail(reason) => steps.push(Step::Say(Tone::Error, reason)),
            FormEnd::Keep | FormEnd::Close => {}
        }
        if let Some((tone, message)) = self.say {
            steps.push(Step::Say(tone, message));
        }
        if self.refresh {
            steps.push(Step::Refresh);
        }
        if self.saved {
            steps.push(Step::Saved);
        }
        steps
    }
}

/// The landing every answer for a page that is still shown starts from. Another design's page is
/// not unlocked: the refresh starts it over.
fn shown(standing: Standing) -> Landing {
    Landing {
        unlock: standing != Standing::OtherDesign,
        ..Landing::nothing()
    }
}

/// The form of an action that succeeded. Another design's page is started over by the refresh,
/// which closes the form.
fn form_of_success(standing: Standing) -> FormEnd {
    if standing == Standing::OtherDesign {
        FormEnd::Keep
    } else {
        FormEnd::Close
    }
}

/// The message of an action that succeeded: a late one says that the design has changed.
fn told(standing: Standing, message: String) -> (Tone, String) {
    if standing == Standing::Same {
        (Tone::Success, message)
    } else {
        (Tone::Info, texts::changed_since(&message))
    }
}

/// An action of the form that failed.
fn failed(standing: Standing, reason: String) -> Landing {
    let base = shown(standing);
    match standing {
        Standing::OtherDesign => Landing {
            say: Some((Tone::Error, reason)),
            refresh: true,
            ..base
        },
        Standing::Edited => Landing {
            form: FormEnd::Fail(reason),
            refresh: true,
            ..base
        },
        Standing::Same | Standing::PageGone => Landing {
            form: FormEnd::Fail(reason),
            ..base
        },
    }
}

/// What the answer of the save form's action does. `is_current` says that the saved design is
/// the design as it stands, not an older step: only then does the new variant become the branch.
#[must_use]
pub fn after_save(
    standing: Standing,
    is_current: bool,
    answer: Result<SavedVariant, String>,
) -> Landing {
    if standing == Standing::PageGone {
        return Landing::nothing();
    }
    match answer {
        Ok(saved) => Landing {
            form: form_of_success(standing),
            branch: (standing == Standing::Same && is_current).then_some(saved.id),
            say: Some(told(standing, texts::saved_text(&saved.name))),
            refresh: true,
            saved: true,
            ..shown(standing)
        },
        Err(reason) => failed(standing, reason),
    }
}

/// What the answer of a rename, a note change or a delete does; `message` is what a success says.
#[must_use]
pub fn after_edit(standing: Standing, message: &str, answer: Result<(), String>) -> Landing {
    if standing == Standing::PageGone {
        return Landing::nothing();
    }
    match answer {
        Ok(()) => Landing {
            form: form_of_success(standing),
            say: Some(told(standing, message.to_owned())),
            refresh: true,
            ..shown(standing)
        },
        Err(reason) => Landing {
            refresh: true,
            ..failed(standing, reason)
        },
    }
}

/// What the answer of a save made outside the form (a trial's or a path's design) does.
///
/// The saved
/// design is not the open one, so an edit of the open design changes nothing, and no form belongs
/// to the action.
#[must_use]
pub fn after_extra_save(standing: Standing, answer: Result<SavedVariant, String>) -> Landing {
    if standing == Standing::PageGone {
        return Landing::nothing();
    }
    let base = shown(standing);
    match answer {
        Ok(saved) => Landing {
            say: Some((Tone::Success, texts::saved_text(&saved.name))),
            refresh: true,
            saved: true,
            ..base
        },
        Err(reason) => Landing {
            say: Some((Tone::Error, reason)),
            refresh: standing == Standing::OtherDesign,
            ..base
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{FormEnd, Landing, Step, Tone, after_edit, after_extra_save, after_save};
    use crate::variants::{origin::Standing, rows::SavedVariant, texts};

    const RENAMED: &str = "Renamed the variant.";
    const FULL: &str = "The library is full.";

    fn saved() -> SavedVariant {
        SavedVariant {
            id: 7,
            name: "A".into(),
        }
    }

    fn refused<T>() -> Result<T, String> {
        Err(FULL.into())
    }

    fn landing(
        unlock: bool,
        form: FormEnd,
        branch: Option<i64>,
        say: Option<(Tone, &str)>,
        refresh: bool,
        saved: bool,
    ) -> Landing {
        Landing {
            unlock,
            form,
            branch,
            say: say.map(|(tone, text)| (tone, text.to_owned())),
            refresh,
            saved,
        }
    }

    fn fail() -> FormEnd {
        FormEnd::Fail(FULL.to_owned())
    }

    const fn success(text: &str) -> (Tone, &str) {
        (Tone::Success, text)
    }

    const fn info(text: &str) -> (Tone, &str) {
        (Tone::Info, text)
    }

    const ERROR: Option<(Tone, &str)> = Some((Tone::Error, FULL));

    #[test]
    fn an_answer_does_to_the_page_what_its_standing_allows() {
        the_rows_of_a_save();
        the_rows_of_an_edit();
        the_rows_of_a_save_outside_the_form();
    }

    fn the_rows_of_a_save() {
        let said = texts::saved_text("A");
        let late = texts::changed_since(&said);
        assert_eq!(
            after_save(Standing::PageGone, true, Ok(saved())),
            Landing::nothing()
        );
        assert_eq!(
            after_save(Standing::PageGone, true, refused()),
            Landing::nothing()
        );
        assert_eq!(
            after_save(Standing::Same, true, Ok(saved())),
            landing(true, FormEnd::Close, Some(7), Some(success(&said)), true, true)
        );
        assert_eq!(
            after_save(Standing::Same, true, refused()),
            landing(true, fail(), None, None, false, false)
        );
        assert_eq!(
            after_save(Standing::Edited, true, Ok(saved())),
            landing(true, FormEnd::Close, None, Some(info(&late)), true, true)
        );
        assert_eq!(
            after_save(Standing::Edited, true, refused()),
            landing(true, fail(), None, None, true, false)
        );
        assert_eq!(
            after_save(Standing::OtherDesign, true, Ok(saved())),
            landing(false, FormEnd::Keep, None, Some(info(&late)), true, true)
        );
        assert_eq!(
            after_save(Standing::OtherDesign, true, refused()),
            landing(false, FormEnd::Keep, None, ERROR, true, false)
        );
    }

    fn the_rows_of_an_edit() {
        let renamed_late = texts::changed_since(RENAMED);
        let edit = |standing: Standing, answer: Result<(), String>| {
            after_edit(standing, RENAMED, answer)
        };
        assert_eq!(edit(Standing::PageGone, Ok(())), Landing::nothing());
        assert_eq!(edit(Standing::PageGone, refused()), Landing::nothing());
        assert_eq!(
            edit(Standing::Same, Ok(())),
            landing(true, FormEnd::Close, None, Some(success(RENAMED)), true, false)
        );
        assert_eq!(
            edit(Standing::Same, refused()),
            landing(true, fail(), None, None, true, false)
        );
        assert_eq!(
            edit(Standing::Edited, Ok(())),
            landing(true, FormEnd::Close, None, Some(info(&renamed_late)), true, false)
        );
        assert_eq!(
            edit(Standing::Edited, refused()),
            landing(true, fail(), None, None, true, false)
        );
        assert_eq!(
            edit(Standing::OtherDesign, Ok(())),
            landing(false, FormEnd::Keep, None, Some(info(&renamed_late)), true, false)
        );
        assert_eq!(
            edit(Standing::OtherDesign, refused()),
            landing(false, FormEnd::Keep, None, ERROR, true, false)
        );
    }

    fn the_rows_of_a_save_outside_the_form() {
        let said = texts::saved_text("A");
        assert_eq!(
            after_extra_save(Standing::PageGone, Ok(saved())),
            Landing::nothing()
        );
        assert_eq!(
            after_extra_save(Standing::PageGone, refused()),
            Landing::nothing()
        );
        for standing in [Standing::Same, Standing::Edited] {
            assert_eq!(
                after_extra_save(standing, Ok(saved())),
                landing(true, FormEnd::Keep, None, Some(success(&said)), true, true)
            );
            assert_eq!(
                after_extra_save(standing, refused()),
                landing(true, FormEnd::Keep, None, ERROR, false, false)
            );
        }
        assert_eq!(
            after_extra_save(Standing::OtherDesign, Ok(saved())),
            landing(false, FormEnd::Keep, None, Some(success(&said)), true, true)
        );
        assert_eq!(
            after_extra_save(Standing::OtherDesign, refused()),
            landing(false, FormEnd::Keep, None, ERROR, true, false)
        );
    }

    #[test]
    fn the_page_is_unlocked_before_it_is_read_again() {
        let said = texts::saved_text("A");
        assert_eq!(
            after_save(Standing::Same, true, Ok(saved())).steps(true),
            vec![
                Step::Unlock,
                Step::Branch(7),
                Step::CloseForm,
                Step::Say(Tone::Success, said),
                Step::Refresh,
                Step::Saved,
            ]
        );
        assert_eq!(
            after_save(Standing::Same, true, Err("x".into())).steps(true),
            vec![Step::Unlock, Step::FailForm("x".to_owned())]
        );
        assert_eq!(
            after_edit(Standing::OtherDesign, "m", Ok(())).steps(true),
            vec![
                Step::Say(Tone::Info, texts::changed_since("m")),
                Step::Refresh
            ]
        );
        assert_eq!(Landing::nothing().steps(true), Vec::new());
    }

    #[test]
    fn only_a_save_of_the_open_design_moves_the_branch() {
        let current = after_save(Standing::Same, true, Ok(saved()));
        let older = after_save(Standing::Same, false, Ok(saved()));
        assert_eq!(current.branch, Some(7));
        assert_eq!(older.branch, None);
        assert_eq!(
            Landing {
                branch: None,
                ..current
            },
            older
        );
        assert_eq!(after_save(Standing::Edited, true, Ok(saved())).branch, None);
    }

    #[test]
    fn a_form_never_outlives_its_success() {
        for standing in [Standing::Same, Standing::Edited] {
            assert_eq!(after_save(standing, true, Ok(saved())).form, FormEnd::Close);
            assert_eq!(after_edit(standing, RENAMED, Ok(())).form, FormEnd::Close);
            assert_eq!(after_save(standing, true, refused()).form, fail());
            assert_eq!(after_edit(standing, RENAMED, refused()).form, fail());
        }
    }

    #[test]
    fn a_failure_without_a_form_is_a_message() {
        let failure = || after_save(Standing::Same, true, Err("x".into()));
        assert_eq!(
            failure().steps(true),
            vec![Step::Unlock, Step::FailForm("x".to_owned())]
        );
        assert_eq!(
            failure().steps(false),
            vec![Step::Unlock, Step::Say(Tone::Error, "x".to_owned())]
        );
        assert_eq!(
            after_save(Standing::Same, true, Ok(saved())).steps(false),
            vec![
                Step::Unlock,
                Step::Branch(7),
                Step::Say(Tone::Success, texts::saved_text("A")),
                Step::Refresh,
                Step::Saved,
            ]
        );
    }
}
