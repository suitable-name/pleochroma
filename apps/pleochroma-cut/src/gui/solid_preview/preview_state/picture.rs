//! The subject and lifetime of a submitted picture.

use super::controller::SolidPreviewState;
use crate::bridge::render_thread::PlanesOwner;
use std::sync::PoisonError;

/// Whose stone a picture shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureSubject {
    Placeholder,
    Design,
    Library { entry_id: i64 },
    Job { job_id: i64 },
    Preview { ticket: u64 },
}

impl From<PlanesOwner> for PictureSubject {
    fn from(owner: PlanesOwner) -> Self {
        match owner {
            PlanesOwner::Builtin => Self::Placeholder,
            PlanesOwner::Editor { .. } => Self::Design,
            PlanesOwner::Catalogue { entry_id } => Self::Library { entry_id },
            PlanesOwner::Job { job_id } => Self::Job { job_id },
        }
    }
}

/// What a request was submitted for: the document, the picture and its subject.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureToken {
    pub document: u64,
    pub picture: u64,
    pub subject: PictureSubject,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Show,
    FileOnly,
    Drop,
}

pub(super) const fn verdict(token: PictureToken, now: PictureToken) -> Verdict {
    if token.document < now.document {
        Verdict::Drop
    } else if token.picture == now.picture {
        Verdict::Show
    } else {
        Verdict::FileOnly
    }
}

impl SolidPreviewState {
    pub(in crate::gui) fn take_picture(&self, subject: PictureSubject) -> PictureToken {
        let mut token = self.picture.lock().unwrap_or_else(PoisonError::into_inner);
        if token.subject != subject {
            token.subject = subject;
            token.picture += 1;
        }
        *token
    }

    pub(in crate::gui) fn token(&self) -> PictureToken {
        *self.picture.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[must_use]
    pub fn verdict_of(&self, token: PictureToken) -> Verdict {
        verdict(token, self.token())
    }

    /// Retires in-flight frames while keeping the picture's subject.
    pub fn retire_picture(&self) {
        self.picture.lock().unwrap_or_else(PoisonError::into_inner).picture += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::solid_preview::preview_state::tests::FakeSink;

    #[test]
    fn the_verdict_follows_the_document_and_the_picture() {
        let stamp = |(document, picture)| PictureToken {
            document,
            picture,
            subject: PictureSubject::Design,
        };
        for (request, now, expected) in [
            ((1, 5), (2, 6), Verdict::Drop),
            ((2, 5), (2, 6), Verdict::FileOnly),
            ((2, 6), (2, 6), Verdict::Show),
            ((3, 6), (2, 6), Verdict::Show),
            ((2, 0), (2, 1), Verdict::FileOnly),
        ] {
            assert_eq!(verdict(stamp(request), stamp(now)), expected);
        }

        let state = SolidPreviewState::new(FakeSink::new());
        assert_eq!(state.token(), PictureToken {
            document: 0,
            picture: 1,
            subject: PictureSubject::Placeholder,
        });
        let first_library = PictureSubject::Library { entry_id: 1 };
        let second_library = PictureSubject::Library { entry_id: 2 };
        assert_eq!(state.take_picture(PictureSubject::Design).picture, 2);
        assert_eq!(state.take_picture(PictureSubject::Design).picture, 2);
        assert_eq!(state.take_picture(first_library).picture, 3);
        let library = state.take_picture(second_library);
        assert_eq!(library.picture, 4);
        assert_eq!(state.token(), library);
        state.retire_picture();
        assert_eq!(state.token(), PictureToken { picture: 5, ..library });
        state.bump_generation_floor(4);
        assert_eq!(state.token(), PictureToken { document: 4, picture: 6, ..library });
        state.bump_generation_floor(3);
        assert_eq!(state.token(), PictureToken { document: 4, picture: 7, ..library });

        for (owner, subject) in [
            (PlanesOwner::Builtin, PictureSubject::Placeholder),
            (PlanesOwner::Editor { generation: 1 }, PictureSubject::Design),
            (PlanesOwner::Catalogue { entry_id: 1 }, first_library),
            (PlanesOwner::Job { job_id: 2 }, PictureSubject::Job { job_id: 2 }),
        ] {
            assert_eq!(PictureSubject::from(owner), subject);
        }
    }
}
