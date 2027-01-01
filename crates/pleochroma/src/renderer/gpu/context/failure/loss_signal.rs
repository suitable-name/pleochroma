//! One-shot device-loss notification shared by the wgpu callback and application listeners.

use std::sync::{Arc, Mutex};

struct Notice {
    reason: wgpu::DeviceLostReason,
    message: String,
}

type Listener = Box<dyn FnOnce(&wgpu::DeviceLostReason, &str) + Send>;

#[derive(Default)]
struct State {
    notice: Option<Arc<Notice>>,
    listeners: Vec<Listener>,
}

#[derive(Default)]
pub(super) struct LossSignal(Mutex<State>);

impl LossSignal {
    pub(super) fn listen(
        &self,
        listener: impl FnOnce(&wgpu::DeviceLostReason, &str) + Send + 'static,
    ) {
        let mut state = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(notice) = state.notice.clone() else {
            state.listeners.push(Box::new(listener));
            return;
        };
        drop(state);
        listener(&notice.reason, &notice.message);
    }

    pub(super) fn publish(&self, reason: wgpu::DeviceLostReason, message: String) {
        let (notice, listeners) = {
            let mut state = self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.notice.is_some() {
                return;
            }
            let notice = Arc::new(Notice { reason, message });
            state.notice = Some(Arc::clone(&notice));
            (notice, std::mem::take(&mut state.listeners))
        };
        for listener in listeners {
            listener(&notice.reason, &notice.message);
        }
    }
}
