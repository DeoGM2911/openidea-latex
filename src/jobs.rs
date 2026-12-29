//! At most one compile per document, and one more after it when something changed meanwhile.

use std::collections::BTreeMap;

pub struct Jobs<H> {
    active: BTreeMap<String, Job<H>>,
    /// The last save each document was compiled for: several previews report the same one.
    saves: BTreeMap<String, u64>,
}

struct Job<H> {
    handle: Option<H>,
    again: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    Start,
    Queued,
    Ignored,
}

impl<H> Default for Jobs<H> {
    fn default() -> Self {
        Self { active: BTreeMap::new(), saves: BTreeMap::new() }
    }
}

impl<H> Jobs<H> {
    /// `save`: the save number for a recompile on save, `None` for the Compile button.
    pub fn request(&mut self, target: &str, save: Option<u64>) -> Ask {
        if let Some(save) = save
            && self.saves.insert(target.to_owned(), save) == Some(save)
        {
            return Ask::Ignored;
        }
        if let Some(job) = self.active.get_mut(target) {
            job.again = true;
            return Ask::Queued;
        }
        self.active.insert(target.to_owned(), Job { handle: None, again: false });
        Ask::Start
    }

    pub fn started(&mut self, target: &str, handle: H) {
        if let Some(job) = self.active.get_mut(target) {
            job.handle = Some(handle);
        }
    }

    /// The compile ended or never started. True: compile once more.
    pub fn finished(&mut self, target: &str) -> bool {
        self.active.remove(target).is_some_and(|job| job.again)
    }

    /// Forgets the compile and the one queued after it; the caller ends the process.
    pub fn stop(&mut self, target: &str) -> Option<H> {
        self.active.remove(target)?.handle
    }

    pub fn is_active(&self, target: &str) -> bool {
        self.active.contains_key(target)
    }

    pub fn running(&mut self) -> impl Iterator<Item = (&str, &mut H)> {
        self.active.iter_mut().filter_map(|(target, job)| Some((target.as_str(), job.handle.as_mut()?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_requests_during_a_compile_give_one_more() {
        let mut jobs = Jobs::default();
        assert_eq!(jobs.request("a", None), Ask::Start);
        jobs.started("a", 1);
        for save in 1..=3 {
            assert_eq!(jobs.request("a", Some(save)), Ask::Queued);
        }
        assert!(jobs.finished("a"));
        assert_eq!(jobs.request("a", None), Ask::Start);
        jobs.started("a", 2);
        assert!(!jobs.finished("a"));
    }

    #[test]
    fn one_save_reported_twice_counts_once() {
        let mut jobs = Jobs::default();
        assert_eq!(jobs.request("a", Some(7)), Ask::Start);
        jobs.started("a", 1);
        assert_eq!(jobs.request("a", Some(7)), Ask::Ignored);
        assert!(!jobs.finished("a"));
        assert_eq!(jobs.request("a", Some(7)), Ask::Ignored);
        assert_eq!(jobs.request("a", Some(8)), Ask::Start);
    }

    #[test]
    fn documents_do_not_wait_for_each_other() {
        let mut jobs = Jobs::default();
        assert_eq!(jobs.request("a", Some(1)), Ask::Start);
        jobs.started("a", 1);
        assert_eq!(jobs.request("b", Some(1)), Ask::Start);
        jobs.started("b", 2);
        assert_eq!(
            jobs.running().map(|(t, h)| (t.to_owned(), *h)).collect::<Vec<_>>(),
            [("a".into(), 1), ("b".into(), 2)]
        );
    }

    #[test]
    fn stop_drops_the_queued_compile_too() {
        let mut jobs = Jobs::default();
        jobs.request("a", None);
        jobs.started("a", 1);
        jobs.request("a", None);
        assert_eq!(jobs.stop("a"), Some(1));
        assert!(!jobs.is_active("a"));
        assert!(!jobs.finished("a"));
        assert_eq!(jobs.request("a", None), Ask::Start);
    }

    #[test]
    fn a_compile_that_never_started_does_not_block_the_next() {
        let mut jobs = Jobs::<u8>::default();
        jobs.request("a", None);
        assert!(!jobs.finished("a"));
        assert_eq!(jobs.request("a", None), Ask::Start);
    }
}
