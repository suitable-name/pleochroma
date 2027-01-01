//! The priority of the planner's threads: the scan's lanes, the planner's lanes and the decoding
//! of the preview pictures run below the window's own thread. The plan itself runs in the core's
//! pipeline (`plan_with`); the application only registers [`lower_thread_priority`] as the hook
//! every planner lane starts with.

/// Lowers the calling thread below normal priority, so a plan that uses every spare core
/// leaves the window's own thread and the rest of the desktop responsive.
#[cfg(windows)]
pub(super) fn lower_thread_priority() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };

    // SAFETY: `GetCurrentThread` returns a pseudo handle that is valid on the calling
    // thread and needs no closing; `SetThreadPriority` only reads its two arguments.
    let lowered =
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) } != 0;
    if !lowered {
        tracing::debug!("Rough planner: could not lower a planner thread's priority");
    }
}

/// Lowers the calling thread below normal priority. Only Windows schedules the planner's
/// threads this way; elsewhere the thread keeps its priority.
#[cfg(not(windows))]
pub(super) const fn lower_thread_priority() {}

#[cfg(test)]
mod tests {
    use pleochroma_rules::{SourceText, flat, module_doc};

    /// The code of `text`, comments and literals blanked, with white space folded.
    fn code_of(name: &str, text: &str) -> String {
        flat(&SourceText::new(name, text).expect("a Rust source").code())
    }

    #[test]
    fn every_helper_thread_of_the_planner_runs_below_the_window() {
        let scan = code_of("scan.rs", include_str!("scan.rs"));
        assert!(scan.contains("stages::lower_thread_priority();"), "the scan's lanes");
        let compute = code_of("compute.rs", include_str!("compute.rs"));
        assert!(
            compute.contains("set_lane_start(stages::lower_thread_priority);"),
            "the planner's lanes"
        );
        let decoding = code_of("design_data.rs", include_str!("results/design_data.rs"));
        assert!(
            decoding.contains("stages::lower_thread_priority();"),
            "the decoding of the previews"
        );
        let doc = module_doc(include_str!("stages.rs")).expect("a module doc");
        assert!(doc.contains("the decoding of the preview pictures"), "{doc}");
    }
}
