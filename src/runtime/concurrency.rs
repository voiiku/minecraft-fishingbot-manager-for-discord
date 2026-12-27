//! Bounded execution for independent bot operations.

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

pub(crate) fn screen_operation_concurrency() -> NonZeroUsize {
    NonZeroUsize::new(
        crate::runtime::config::ManagerConfig::get_or_init()
            .runtime
            .screen_operation_concurrency,
    )
    .expect("validated screen operation concurrency must be nonzero")
}

/// Runs an operation over a slice with bounded workers and preserves result order.
pub(crate) fn map_bounded<T: Sync, R: Send>(
    items: &[T],
    max_concurrent: NonZeroUsize,
    action: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    if items.len() <= 1 || max_concurrent.get() == 1 {
        return items.iter().map(action).collect();
    }

    let next_index = AtomicUsize::new(0);
    let worker_count = max_concurrent.get().min(items.len());
    thread::scope(|scope| {
        let next_index = &next_index;
        let workers = (0..worker_count)
            .map(|_| {
                let action = &action;
                scope.spawn(move || {
                    let mut results = Vec::new();
                    loop {
                        let index = next_index.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(index) else {
                            break;
                        };
                        results.push((index, action(item)));
                    }
                    results
                })
            })
            .collect::<Vec<_>>();

        let mut results = (0..items.len()).map(|_| None).collect::<Vec<_>>();
        for worker in workers {
            for (index, result) in worker.join().expect("bounded worker panicked") {
                results[index] = Some(result);
            }
        }
        results
            .into_iter()
            .map(|result| result.expect("bounded worker omitted a result"))
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Condvar, Mutex};
    use std::time::Duration;

    #[test]
    fn bounded_map_limits_workers_and_preserves_input_order() {
        let items = [0, 1, 2, 3];
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let calls: [AtomicUsize; 4] = std::array::from_fn(|_| AtomicUsize::new(0));
        let gate = (Mutex::new((0, false, Vec::new())), Condvar::new());
        let results = map_bounded(&items, NonZeroUsize::new(2).unwrap(), |item| {
            let current = active.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(current, Ordering::SeqCst);
            calls[*item].fetch_add(1, Ordering::SeqCst);
            if *item < 2 {
                let (state, changed) = &gate;
                let mut state = state.lock().unwrap();
                state.0 += 1;
                changed.notify_all();
                state = changed
                    .wait_timeout_while(state, Duration::from_secs(2), |state| state.0 < 2)
                    .unwrap()
                    .0;
                if *item == 0 {
                    state = changed
                        .wait_timeout_while(state, Duration::from_secs(2), |state| !state.1)
                        .unwrap()
                        .0;
                } else {
                    state.1 = true;
                }
                state.2.push(*item);
                changed.notify_all();
            }
            active.fetch_sub(1, Ordering::SeqCst);
            if *item == 2 {
                Err("failed")
            } else {
                Ok(item * 2)
            }
        });
        assert_eq!(results, [Ok(0), Ok(2), Err("failed"), Ok(6)]);
        assert_eq!(peak.load(Ordering::SeqCst), 2);
        assert_eq!(gate.0.lock().unwrap().2, [1, 0]);
        assert!(calls.iter().all(|count| count.load(Ordering::SeqCst) == 1));
    }

    #[test]
    fn bounded_map_handles_empty_single_and_serial_inputs() {
        let calls = AtomicUsize::new(0);
        let action = |item: &usize| {
            calls.fetch_add(1, Ordering::SeqCst);
            item * 2
        };
        let parallel = NonZeroUsize::new(4).unwrap();
        assert!(map_bounded(&[], parallel, action).is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(map_bounded(&[3], parallel, action), [6]);
        assert_eq!(
            map_bounded(&[3, 1, 2], NonZeroUsize::new(1).unwrap(), action),
            [6, 2, 4]
        );
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        assert_eq!(map_bounded(&[3, 1], parallel, action), [6, 2]);
        assert_eq!(calls.load(Ordering::SeqCst), 6);
    }
}
