//! Opt-in CPU profiling, built only with the `profiling` cargo feature.
//!
//! Without the feature every item here compiles to nothing: [`span`]
//! returns a zero-sized value with no destructor, so the timing calls
//! left in the event loop and the drawing code cost nothing in normal
//! builds, and no profiling dependency is linked.
//!
//! With the feature (`cargo run --profile profiling --features profiling`):
//!
//! - Named spans time the event loop's work: each key, pointer move,
//!   wheel turn and frame, and the main steps inside a frame. Their
//!   count, mean, worst and total time are printed to stderr every
//!   10 seconds while the app is busy, and once more at exit.
//! - A top-level span slower than `NOTEGRAPH_PROFILE_SLOW_MS`
//!   (default 16 ms, one frame at 60 Hz) is printed as it happens, with
//!   the steps inside it that took longest.
//! - A small box in the window's top right corner shows the last and
//!   worst recent times of frames and input, unless
//!   `NOTEGRAPH_PROFILE_HUD=0`.
//! - With `NOTEGRAPH_FLAMEGRAPH=FILE.svg`, the whole run is sampled
//!   (pprof, 999 Hz) and a flame graph is written to FILE.svg when the
//!   window closes.

#[cfg(feature = "profiling")]
pub use enabled::*;

#[cfg(not(feature = "profiling"))]
pub use disabled::*;

#[cfg(not(feature = "profiling"))]
mod disabled {
    /// A timed region; without the `profiling` feature, nothing.
    pub struct Span;

    impl Span {
        /// Ends the region before the end of its scope.
        #[inline(always)]
        pub fn end(self) {}
    }

    /// Starts timing `name` until the returned value is dropped; without
    /// the `profiling` feature, does nothing.
    #[inline(always)]
    pub fn span(_name: &'static str) -> Span {
        Span
    }

    /// Whether the timing box is drawn; never without the feature.
    #[inline(always)]
    pub fn hud_lines() -> Option<Vec<String>> {
        None
    }

    /// Prints a report if one is due; nothing without the feature.
    #[inline(always)]
    pub fn tick() {}

    /// Starts the sampling profiler if asked; nothing without the feature.
    #[inline(always)]
    pub fn start() -> Session {
        Session
    }

    /// The sampling profiler's run; nothing without the feature.
    pub struct Session;

    impl Session {
        /// Writes what was profiled; nothing without the feature.
        #[inline(always)]
        pub fn finish(self) {}
    }
}

#[cfg(feature = "profiling")]
mod enabled {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    /// How often the span table is printed while there is activity.
    pub const REPORT_INTERVAL: Duration = Duration::from_secs(10);

    /// How long a span's "worst recent" time is kept for the timing box.
    const RECENT: Duration = Duration::from_secs(2);

    /// Spans shown in the timing box, in order, with their labels.
    const HUD_SPANS: [(&str, &str); 4] = [
        ("frame", "frame"),
        ("key", "key"),
        ("pointer", "pointer"),
        ("wheel", "wheel"),
    ];

    /// Times of one named span.
    #[derive(Clone, Default)]
    struct Stat {
        count: u64,
        total: Duration,
        max: Duration,
        last: Duration,
        recent_max: Duration,
        recent_since: Option<Instant>,
    }

    impl Stat {
        fn add(&mut self, took: Duration, now: Instant) {
            self.count += 1;
            self.total += took;
            self.max = self.max.max(took);
            self.last = took;
            if self
                .recent_since
                .is_none_or(|since| now.duration_since(since) > RECENT)
            {
                self.recent_since = Some(now);
                self.recent_max = Duration::ZERO;
            }
            self.recent_max = self.recent_max.max(took);
        }
    }

    /// Everything recorded on this (the event loop's) thread.
    struct Profiler {
        /// Per span name: since the last report, and since start.
        stats: Vec<(&'static str, Stat, Stat)>,
        /// Open spans, innermost last.
        depth: usize,
        /// Steps inside the current top-level span, for slow reports.
        children: Vec<(&'static str, usize, Duration)>,
        last_report: Instant,
        slow: Duration,
        hud: bool,
    }

    impl Profiler {
        fn new() -> Self {
            let slow = std::env::var("NOTEGRAPH_PROFILE_SLOW_MS")
                .ok()
                .and_then(|ms| ms.parse::<f64>().ok())
                .unwrap_or(16.0);
            let hud = std::env::var("NOTEGRAPH_PROFILE_HUD").map_or(true, |v| v != "0");
            Profiler {
                stats: Vec::new(),
                depth: 0,
                children: Vec::new(),
                last_report: Instant::now(),
                slow: Duration::from_secs_f64(slow / 1000.0),
                hud,
            }
        }

        fn stat(&mut self, name: &'static str) -> (&mut Stat, &mut Stat) {
            let at = match self.stats.iter().position(|(n, ..)| *n == name) {
                Some(at) => at,
                None => {
                    self.stats.push((name, Stat::default(), Stat::default()));
                    self.stats.len() - 1
                }
            };
            let (_, window, all) = &mut self.stats[at];
            (window, all)
        }

        fn record(&mut self, name: &'static str, took: Duration, now: Instant) {
            self.depth -= 1;
            let (window, all) = self.stat(name);
            window.add(took, now);
            all.add(took, now);
            if self.depth > 0 {
                self.children.push((name, self.depth, took));
                return;
            }
            if took >= self.slow {
                let mut steps = std::mem::take(&mut self.children);
                steps.sort_by_key(|step| std::cmp::Reverse(step.2));
                let steps: Vec<String> = steps
                    .iter()
                    .take(6)
                    .map(|(n, depth, t)| format!("{}{n} {}", "  ".repeat(*depth), ms(*t)))
                    .collect();
                eprintln!(
                    "notegraph profile: slow {name}: {}\n  {}",
                    ms(took),
                    steps.join("\n  ")
                );
            }
            self.children.clear();
        }

        fn report(&mut self, title: &str, whole_run: bool) {
            let mut rows: Vec<(&str, Stat)> = self
                .stats
                .iter()
                .map(|(n, w, a)| (*n, if whole_run { a.clone() } else { w.clone() }))
                .filter(|(_, s)| s.count > 0)
                .collect();
            if rows.is_empty() {
                return;
            }
            rows.sort_by_key(|row| std::cmp::Reverse(row.1.total));
            let mut out = format!(
                "notegraph profile: {title}\n  {:<30} {:>7} {:>10} {:>10} {:>10}\n",
                "span", "count", "mean", "worst", "total"
            );
            for (name, s) in rows {
                let mean = s.total / s.count.max(1) as u32;
                out.push_str(&format!(
                    "  {name:<30} {:>7} {:>10} {:>10} {:>10}\n",
                    s.count,
                    ms(mean),
                    ms(s.max),
                    ms(s.total)
                ));
            }
            eprint!("{out}");
            for (_, window, _) in &mut self.stats {
                *window = Stat::default();
            }
        }
    }

    fn ms(d: Duration) -> String {
        format!("{:.2} ms", d.as_secs_f64() * 1000.0)
    }

    thread_local! {
        static PROFILER: RefCell<Profiler> = RefCell::new(Profiler::new());
    }

    /// A timed region: the time from [`span`] to its drop is recorded
    /// under its name.
    #[must_use = "a span times the region until it is dropped"]
    pub struct Span {
        name: &'static str,
        start: Instant,
    }

    /// Starts timing `name` until the returned value is dropped.
    pub fn span(name: &'static str) -> Span {
        PROFILER.with(|p| p.borrow_mut().depth += 1);
        Span {
            name,
            start: Instant::now(),
        }
    }

    impl Span {
        /// Ends the region before the end of its scope.
        pub fn end(self) {}
    }

    impl Drop for Span {
        fn drop(&mut self) {
            let now = Instant::now();
            let took = now.duration_since(self.start);
            PROFILER.with(|p| p.borrow_mut().record(self.name, took, now));
        }
    }

    /// The timing box's lines: the last and worst recent time of frames
    /// and input. `None` when the box is turned off.
    pub fn hud_lines() -> Option<Vec<String>> {
        PROFILER.with(|p| {
            let p = p.borrow();
            if !p.hud {
                return None;
            }
            let lines = HUD_SPANS
                .iter()
                .filter_map(|(name, label)| {
                    let (_, _, all) = p.stats.iter().find(|(n, ..)| n == name)?;
                    let worst = all.recent_max.as_secs_f64() * 1000.0;
                    let last = all.last.as_secs_f64() * 1000.0;
                    Some(format!("{label:<7} {last:>6.2} ms  max {worst:>6.2}"))
                })
                .collect();
            Some(lines)
        })
    }

    /// Prints the span table if [`REPORT_INTERVAL`] has passed since the
    /// last one; called once each time the event loop waits.
    pub fn tick() {
        PROFILER.with(|p| {
            let mut p = p.borrow_mut();
            if p.last_report.elapsed() >= REPORT_INTERVAL {
                p.last_report = Instant::now();
                p.report("last 10 s", false);
            }
        });
    }

    /// The run's sampling profiler, when `NOTEGRAPH_FLAMEGRAPH` asks
    /// for one.
    pub struct Session {
        sampler: Option<(pprof::ProfilerGuard<'static>, PathBuf)>,
    }

    /// Starts the sampling profiler if `NOTEGRAPH_FLAMEGRAPH` names a
    /// file to write the flame graph to.
    pub fn start() -> Session {
        let path = std::env::var_os("NOTEGRAPH_FLAMEGRAPH").map(PathBuf::from);
        let sampler = path.and_then(|path| {
            match pprof::ProfilerGuardBuilder::default()
                .frequency(999)
                .blocklist(&["libc", "libgcc", "pthread", "vdso"])
                .build()
            {
                Ok(guard) => Some((guard, path)),
                Err(err) => {
                    eprintln!("notegraph profile: cannot start the sampler: {err}");
                    None
                }
            }
        });
        Session { sampler }
    }

    impl Session {
        /// Prints the whole run's span table, and writes the flame graph
        /// if one was asked for.
        pub fn finish(self) {
            PROFILER.with(|p| p.borrow_mut().report("whole run", true));
            let Some((guard, path)) = self.sampler else {
                return;
            };
            let written = guard
                .report()
                .build()
                .map_err(|e| e.to_string())
                .and_then(|report| {
                    let file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
                    report.flamegraph(file).map_err(|e| e.to_string())
                });
            match written {
                Ok(()) => eprintln!("notegraph profile: flame graph in {}", path.display()),
                Err(err) => eprintln!("notegraph profile: cannot write {}: {err}", path.display()),
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn spans_record_counts_and_nesting() {
            {
                let _outer = span("test-outer");
                let _inner = span("test-inner");
            }
            {
                let _outer = span("test-outer");
            }
            PROFILER.with(|p| {
                let p = p.borrow();
                assert_eq!(p.depth, 0, "every span closed");
                let count = |name| {
                    p.stats
                        .iter()
                        .find(|(n, ..)| *n == name)
                        .map(|(_, _, all)| all.count)
                };
                assert_eq!(count("test-outer"), Some(2));
                assert_eq!(count("test-inner"), Some(1));
                assert!(p.children.is_empty(), "cleared after a top-level span");
            });
        }

        #[test]
        fn the_timing_box_lists_frames_once_one_is_drawn() {
            span("frame").end();
            let lines = hud_lines().unwrap();
            assert!(lines.iter().any(|l| l.starts_with("frame")), "{lines:?}");
        }
    }
}
