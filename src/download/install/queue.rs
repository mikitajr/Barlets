//! The queue belongs to the running app, not an open settings window. Only
//! the front job can own a worker. Pending jobs have no network resources.
use super::{Error, Tool};
use std::collections::VecDeque;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InstallState {
    Queued,
    Running(u8),
    Stopping,
}

#[derive(Default)]
pub struct InstallQueue {
    // At most one request per tool. Check its intent again after any scan.
    waiting: VecDeque<(Tool, bool)>,
    active: Option<(Tool, InstallState)>,
    errors: [Option<Error>; 2],
}

impl InstallQueue {
    pub fn busy(&self) -> bool {
        self.active.is_some() || !self.waiting.is_empty()
    }

    pub fn state(&self, tool: Tool) -> Option<InstallState> {
        match self.active {
            Some((current, state)) if current == tool => Some(state),
            _ => self
                .waiting
                .iter()
                .any(|&(t, _)| t == tool)
                .then_some(InstallState::Queued),
        }
    }

    pub fn error(&self, tool: Tool) -> Option<Error> {
        self.errors[tool.index()]
    }

    pub fn clear_error(&mut self, tool: Tool) {
        self.errors[tool.index()] = None;
    }

    pub fn enqueue(&mut self, tool: Tool, replace: bool) {
        if self.state(tool).is_none() {
            self.clear_error(tool);
            self.waiting.push_back((tool, replace));
        }
    }

    pub fn begin(&mut self) -> Option<(Tool, bool)> {
        if self.active.is_some() {
            return None;
        }
        let job = self.waiting.pop_front()?;
        self.active = Some((job.0, InstallState::Running(0)));
        Some(job)
    }

    pub fn progress(&mut self, tool: Tool, percent: u8) {
        if let Some((current, InstallState::Running(value))) = &mut self.active
            && *current == tool
        {
            *value = (*value).max(percent.min(100));
        }
    }

    /// Return true only if there is a worker to signal. Never cancel the
    /// active download when the user removes the other tool from the queue.
    pub fn cancel(&mut self, tool: Tool) -> bool {
        if let Some((current, state)) = &mut self.active
            && *current == tool
        {
            *state = InstallState::Stopping;
            return true;
        }
        self.waiting.retain(|&(t, _)| t != tool);
        false
    }

    pub fn finish(&mut self, tool: Tool, error: Option<Error>) -> bool {
        if !self.active.is_some_and(|(current, _)| current == tool) {
            return false;
        }
        self.active = None;
        self.errors[tool.index()] = error.filter(|&e| e != Error::Cancelled);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{InstallState::*, Tool::*, *};

    #[test]
    fn both_orders_work_and_a_failed_tool_does_not_block_its_neighbour() {
        for (one, two) in [(Video, Gallery), (Gallery, Video)] {
            let mut queue = InstallQueue::default();
            queue.enqueue(one, true);
            queue.enqueue(two, true);
            queue.enqueue(one, true);
            assert_eq!(queue.begin(), Some((one, true)));
            queue.enqueue(two, false);
            queue.progress(one, 40);
            queue.progress(one, 12);
            queue.progress(two, 90);
            assert_eq!(queue.state(one), Some(Running(40)));
            assert_eq!(queue.state(two), Some(Queued));
            assert_eq!(queue.begin(), None);
            assert!(queue.finish(one, Some(Error::Network)));
            assert!(queue.busy());
            assert_eq!(queue.begin(), Some((two, true)));
            assert!(!queue.finish(one, None));
            assert_eq!(queue.state(two), Some(Running(0)));
            assert!(queue.finish(two, None));
            assert_eq!(queue.error(one), Some(Error::Network));
            assert_eq!(queue.error(two), None);
            assert!(!queue.busy());
            queue.enqueue(one, true);
            assert_eq!(queue.error(one), None);
            assert_eq!(queue.begin(), Some((one, true)));
        }
    }

    #[test]
    fn stop_only_targets_the_selected_job_and_waits_for_active_workers() {
        let mut queue = InstallQueue::default();
        queue.enqueue(Video, false);
        queue.enqueue(Gallery, true);
        assert_eq!(queue.begin(), Some((Video, false)));
        assert!(!queue.cancel(Gallery));
        assert_eq!(queue.state(Gallery), None);
        assert_eq!(queue.state(Video), Some(Running(0)));
        queue.enqueue(Gallery, true);
        assert!(queue.cancel(Video));
        queue.progress(Video, 88);
        assert_eq!(queue.state(Video), Some(Stopping));
        assert_eq!(queue.begin(), None);
        assert!(queue.finish(Video, Some(Error::Cancelled)));
        assert_eq!(queue.error(Video), None);
        assert_eq!(queue.begin(), Some((Gallery, true)));
        assert!(queue.finish(Gallery, None));
        assert!(!queue.busy());
    }
}
