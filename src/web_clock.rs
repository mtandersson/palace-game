use std::time::Duration;

#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub(crate) struct Instant(Duration);

impl Instant {
    pub fn now() -> Self {
        #[link(wasm_import_module = "env")]
        extern "C" {
            fn palace_seconds() -> f64;
        }
        // SAFETY: the web loader provides a monotonic timestamp in seconds.
        Self(Duration::from_secs_f64(unsafe { palace_seconds() }))
    }
    pub fn elapsed(self) -> Duration {
        Self::now().0.saturating_sub(self.0)
    }
}

impl std::ops::Add<Duration> for Instant {
    type Output = Self;
    fn add(self, d: Duration) -> Self {
        Self(self.0 + d)
    }
}
impl std::ops::Sub<Duration> for Instant {
    type Output = Self;
    fn sub(self, d: Duration) -> Self {
        Self(self.0 - d)
    }
}
