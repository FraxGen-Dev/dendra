const SMALL: usize = 200;
const MOST: usize = 8;

pub(super) fn threads(n: usize) -> usize {
    if n < SMALL {
        return 1;
    }
    let most = std::thread::available_parallelism().map_or(1, |p| p.get().min(MOST));
    n.div_ceil(SMALL).min(most)
}

pub(super) fn map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    spread(items, threads(items.len()), f)
}

pub(super) fn both<A, B: Send>(
    n: usize,
    a: impl FnOnce() -> A,
    b: impl FnOnce() -> B + Send,
) -> (A, B) {
    if threads(n) == 1 {
        return (a(), b());
    }
    std::thread::scope(|s| {
        let b = s.spawn(b);
        let a = a();
        (a, b.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
    })
}

pub(super) fn few<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    spread(items, items.len().min(MOST), f)
}

pub(crate) fn files<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    const TAKE: usize = 16;
    const EACH: usize = 64;
    let most = std::thread::available_parallelism().map_or(1, |p| p.get().min(MOST));
    let n = items.len().div_ceil(EACH).min(most);
    if n <= 1 {
        return items.iter().map(f).collect();
    }
    let (f, next) = (&f, &AtomicUsize::new(0));
    let mut parts: Vec<(usize, Vec<R>)> = std::thread::scope(|s| {
        let run: Vec<_> = (0..n)
            .map(|_| {
                s.spawn(move || {
                    let mut got = Vec::new();
                    loop {
                        let at = next.fetch_add(TAKE, Ordering::Relaxed);
                        let Some(rest) = items.get(at..).filter(|r| !r.is_empty()) else {
                            return got;
                        };
                        let part = &rest[..rest.len().min(TAKE)];
                        got.push((at, part.iter().map(f).collect::<Vec<R>>()));
                    }
                })
            })
            .collect();
        run.into_iter()
            .flat_map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    parts.sort_by_key(|(at, _)| *at);
    parts.into_iter().flat_map(|(_, r)| r).collect()
}

fn spread<T: Sync, R: Send>(items: &[T], n: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if n <= 1 {
        return items.iter().map(f).collect();
    }
    let f = &f;
    std::thread::scope(|s| {
        let parts: Vec<_> = items
            .chunks(items.len().div_ceil(n))
            .map(|part| s.spawn(move || part.iter().map(f).collect::<Vec<R>>()))
            .collect();
        parts
            .into_iter()
            .flat_map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn 나눠_해도_차례가_그대로다() {
        for n in [0usize, 1, 2, 5, 11, 4001] {
            let v: Vec<usize> = (0..n).collect();
            let want: Vec<usize> = v.iter().map(|x| x * 3).collect();
            assert_eq!(super::few(&v, |x| x * 3), want);
            assert_eq!(super::map(&v, |x| x * 3), want);
            assert_eq!(super::files(&v, |x| x * 3), want);
        }
    }
}
