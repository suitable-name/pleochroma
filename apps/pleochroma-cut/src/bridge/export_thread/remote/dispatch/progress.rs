//! Coherent export progress and preview snapshots while the remote lane is running.

use crate::bridge::export_thread::preview::ThumbSums;
use glam::Vec3;
use pleochroma::optics::raytracer::FrameSolveReport;
use pleochroma_net::client::Accumulator;
#[cfg(test)]
use std::sync::atomic::AtomicU32;
use std::{
    collections::VecDeque,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

struct RemoteSums {
    accum: Vec<Vec3>,
    traced: u32,
    /// What the merged chunks lost to failed crystal boundary solves.
    lost: FrameSolveReport,
}

/// The verified samples in the upper 32 bits and the running ones in the lower.
fn packed(verified: u32, running: u32) -> u64 {
    (u64::from(verified) << 32) | u64::from(running)
}

/// The verified and the running samples of [`packed`].
fn unpacked(counts: u64) -> (u32, u32) {
    let half = |bits: u64| u32::try_from(bits).unwrap_or(u32::MAX);
    (half(counts >> 32), half(counts & u64::from(u32::MAX)))
}

/// Merged pixels and their count share one lock. The running count is what the coordinator
/// says about the chunk it works on; it has no pixels.
pub(in crate::bridge::export_thread) struct RemoteProgress {
    sums: Mutex<RemoteSums>,
    /// Both counts in one number, so a reader never sees a chunk twice or not at all.
    counts: AtomicU64,
    notes: Mutex<VecDeque<String>>,
    /// How many times the sums were folded into a thumbnail (tests count them).
    #[cfg(test)]
    snapshots: AtomicU32,
}

impl RemoteProgress {
    pub(in crate::bridge::export_thread) fn new(pixel_count: usize) -> Self {
        Self {
            sums: Mutex::new(RemoteSums {
                accum: vec![Vec3::ZERO; pixel_count],
                traced: 0,
                lost: FrameSolveReport::default(),
            }),
            counts: AtomicU64::new(0),
            notes: Mutex::new(VecDeque::new()),
            #[cfg(test)]
            snapshots: AtomicU32::new(0),
        }
    }

    /// How many times [`Self::fold_into`] has run.
    #[cfg(test)]
    pub(in crate::bridge::export_thread) fn snapshot_count(&self) -> u32 {
        self.snapshots.load(Ordering::Relaxed)
    }

    /// Lands one finished chunk of `done` samples with per-pixel `sums`, as the lane does.
    ///
    /// For tests outside this module; it goes through [`Self::finish_chunk`].
    #[cfg(test)]
    pub(in crate::bridge::export_thread) fn land_test_chunk(
        &self,
        size: (u32, u32),
        sums: &[Vec3],
        done: u32,
    ) {
        use pleochroma_net::{
            messages::{FrameHeader, StreamEvent},
            radiance,
        };
        let mut accumulator = Accumulator::new(size.0, size.1);
        accumulator.begin_request_contiguous(7, 11, done);
        let bytes = radiance::as_bytes(sums).to_vec();
        let header = FrameHeader::for_payload_sized(7, 11, done, size, &bytes);
        accumulator
            .apply_owned(&StreamEvent::Frame(header), Some(bytes))
            .expect("the test chunk is a valid frame");
        assert!(self.finish_chunk(&Mutex::new(accumulator), done));
    }

    /// Queues `note` as the lane does, for tests outside this module.
    #[cfg(test)]
    pub(in crate::bridge::export_thread) fn post_test_note(&self, note: &str) {
        self.push_note(note.to_owned());
    }

    /// A chunk that ends with nothing accepted, for tests outside this module.
    #[cfg(test)]
    pub(in crate::bridge::export_thread) fn drop_test_chunk(&self) {
        assert!(self.finish_chunk(&Mutex::new(Accumulator::new(1, 1)), 0));
    }

    fn lock(&self) -> MutexGuard<'_, RemoteSums> {
        self.sums.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn finish_chunk(&self, accumulator: &Mutex<Accumulator>, done: u32) -> bool {
        let mut sums = self.lock();
        if done == 0 {
            self.publish(sums.traced);
            return true;
        }
        let chunk = accumulator.lock().unwrap_or_else(PoisonError::into_inner);
        if done != chunk.samples_done() || sums.accum.len() != chunk.buffer().len() {
            self.publish(sums.traced);
            return false;
        }
        for (dst, src) in sums.accum.iter_mut().zip(chunk.buffer()) {
            *dst += *src;
        }
        chunk.lost_light().add_to(&mut sums.lost);
        drop(chunk);
        sums.traced += done;
        self.publish(sums.traced);
        true
    }

    /// Stores `verified` with no running samples; called under the lock of the sums.
    fn publish(&self, verified: u32) {
        self.counts.store(packed(verified, 0), Ordering::Relaxed);
    }

    /// Notes how far the coordinator says it is in the chunk it works on.
    pub(in crate::bridge::export_thread) fn note_running(&self, samples: u32) {
        // The closure never refuses, so there is no error to handle.
        let _ = self
            .counts
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |counts| {
                Some(packed(unpacked(counts).0, samples))
            });
    }

    /// The count of the progress bar: the verified samples and the running ones. It can be
    /// read while a full frame is being merged.
    pub(in crate::bridge::export_thread) fn shown_samples(&self) -> u32 {
        let (verified, running) = unpacked(self.counts.load(Ordering::Relaxed));
        verified.saturating_add(running)
    }

    /// Adds the merged sums to `thumb` and returns the verified samples they hold.
    pub(in crate::bridge::export_thread) fn fold_into(&self, thumb: &mut ThumbSums) -> u32 {
        #[cfg(test)]
        self.snapshots.fetch_add(1, Ordering::Relaxed);
        let sums = self.lock();
        thumb.add(&sums.accum);
        let traced = sums.traced;
        drop(sums);
        traced
    }

    /// Queues `note` as a note of the render.
    pub(super) fn push_note(&self, note: String) {
        self.notes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(note);
    }

    pub(in crate::bridge::export_thread) fn take_note(&self) -> Option<String> {
        self.notes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
    }

    /// What the merged remote chunks lost to failed crystal boundary solves.
    pub(in crate::bridge::export_thread) fn lost_report(&self) -> FrameSolveReport {
        self.lock().lost.clone()
    }

    pub(in crate::bridge::export_thread) fn committed_samples(&self) -> u32 {
        self.lock().traced
    }

    pub(in crate::bridge::export_thread) fn into_buffer(self) -> Vec<Vec3> {
        self.sums
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
            .accum
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_net::{
        messages::{FrameHeader, StreamEvent},
        radiance,
    };
    use std::thread;

    /// Fails when the remote chunks' losses do not reach the export's report, a chunk
    /// that is thrown away is counted, or a clean chunk makes the report dirty.
    #[test]
    fn only_the_merged_chunks_losses_reach_the_report() {
        use pleochroma_net::messages::LostLight;
        let chunk = |solves, pixels| {
            let mut accumulator = Accumulator::new(1, 1);
            accumulator.begin_request_contiguous(7, 0, 4);
            let bytes = radiance::as_bytes(&[Vec3::ONE]).to_vec();
            let header = FrameHeader::for_payload_sized(7, 0, 4, (1, 1), &bytes)
                .with_lost(LostLight { solves, pixels });
            accumulator
                .apply_owned(&StreamEvent::Frame(header), Some(bytes))
                .expect("a loss that fits the picture");
            Mutex::new(accumulator)
        };
        let progress = RemoteProgress::new(1);
        assert!(progress.finish_chunk(&chunk(0, 0), 4));
        assert!(progress.lost_report().is_clean());
        assert!(
            !progress.finish_chunk(&chunk(9, 1), 3),
            "not the chunk's count"
        );
        assert!(progress.lost_report().is_clean());
        assert!(progress.finish_chunk(&chunk(2, 1), 4));
        assert!(progress.finish_chunk(&chunk(5, 1), 4));
        assert_eq!(progress.lost_report().solve_count(), 7);
    }

    /// A 1 x 1 chunk of 4 samples with the sum `sum`.
    fn chunk_of_four(sum: f32) -> Mutex<Accumulator> {
        let mut accumulator = Accumulator::new(1, 1);
        accumulator.begin_request_contiguous(7, 11, 4);
        let bytes = radiance::as_bytes(&[Vec3::splat(sum)]).to_vec();
        let frame = StreamEvent::Frame(FrameHeader::for_payload_sized(7, 11, 4, (1, 1), &bytes));
        accumulator
            .apply_owned(&frame, Some(bytes))
            .expect("a valid frame");
        Mutex::new(accumulator)
    }

    #[test]
    fn a_chunk_is_counted_once_across_the_handover() {
        let progress = RemoteProgress::new(1);
        let chunk = chunk_of_four(12.0);
        progress.note_running(4);
        thread::scope(|s| {
            let writer = s.spawn(|| progress.finish_chunk(&chunk, 4));
            while progress.committed_samples() != 4 {
                assert_eq!(progress.shown_samples(), 4);
            }
            assert_eq!(progress.shown_samples(), 4);
            assert!(writer.join().expect("the writer ends"));
        });
        assert_eq!(progress.into_buffer()[0] / 4.0, Vec3::splat(3.0));
    }

    #[test]
    fn the_two_counts_share_one_number() {
        for pair in [(0, 0), (7, 0), (0, 9), (u32::MAX, u32::MAX)] {
            assert_eq!(unpacked(packed(pair.0, pair.1)), pair);
        }
        let progress = RemoteProgress::new(1);
        let chunk = chunk_of_four(1.0);
        progress.note_running(9);
        assert_eq!(progress.shown_samples(), 9);
        assert!(!progress.finish_chunk(&chunk, 3));
        assert_eq!(progress.shown_samples(), 0);
        progress.note_running(9);
        assert_eq!(progress.shown_samples(), 9);
        assert!(progress.finish_chunk(&chunk, 0));
        assert_eq!(progress.shown_samples(), 0);
    }

    #[test]
    fn notes_come_out_in_the_order_they_were_left() {
        let progress = RemoteProgress::new(1);
        progress.push_note("a".into());
        progress.push_note("b".into());
        assert_eq!(progress.take_note().as_deref(), Some("a"));
        assert_eq!(progress.take_note().as_deref(), Some("b"));
        assert_eq!(progress.take_note(), None);
    }

    #[test]
    fn a_thumbnail_reads_the_remote_sums_where_they_are() {
        let red = Vec3::new(0.4124, 0.2126, 0.0193) * 8.0;
        let direct = |sums: &[Vec3], samples| {
            let mut thumb = ThumbSums::new(4, 4);
            thumb.add(sums);
            thumb.into_picture(samples)
        };
        let progress = RemoteProgress::new(16);
        progress.land_test_chunk((4, 4), &[red; 16], 4);
        let mut thumb = ThumbSums::new(4, 4);
        assert_eq!(progress.fold_into(&mut thumb), 4);
        assert_eq!(
            thumb.into_picture(4).as_slice(),
            direct(&[red; 16], 4).as_slice()
        );
        progress.land_test_chunk((4, 4), &[red; 16], 4);
        let mut thumb = ThumbSums::new(4, 4);
        assert_eq!(progress.fold_into(&mut thumb), 8);
        assert_eq!(
            thumb.into_picture(8).as_slice(),
            direct(&[red * 2.0; 16], 8).as_slice()
        );
        assert_eq!(progress.snapshot_count(), 2);
    }
}
