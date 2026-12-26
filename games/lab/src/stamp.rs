//! Which state of the game this is, and how old. `build.rs` writes it down.
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const VERSION: &str = concat!(env!("BUILD_COMMIT"), ", built ", env!("BUILD_WHEN"));
/// Builds older than 12 hours are highlighted as stale in the HUD.
const OLD: Duration = Duration::from_secs(12 * 3600);

/// How long ago it was built.
pub fn age() -> Duration {
    let built = env!("BUILD_SECONDS")
        .parse()
        .map_or(Duration::ZERO, Duration::from_secs);
    SystemTime::now()
        .duration_since(UNIX_EPOCH + built)
        .unwrap_or_default()
}
pub fn old(age: Duration) -> bool {
    age > OLD
}
pub fn ago(age: Duration) -> String {
    let minutes = age.as_secs() / 60;
    match minutes {
        0 => "just now".into(),
        1..120 => format!("{minutes} min ago"),
        120..2880 => format!("{} h ago", minutes / 60),
        _ => format!("{} days ago", minutes / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_age_is_said_in_the_unit_that_fits() {
        let said = |minutes: u64| ago(Duration::from_secs(60 * minutes + 59));
        let all = [0, 1, 119, 120, 2879, 2880].map(said);
        assert_eq!(
            all,
            [
                "just now",
                "1 min ago",
                "119 min ago",
                "2 h ago",
                "47 h ago",
                "2 days ago"
            ]
        );
        assert!(!old(Duration::from_secs(3600)) && old(Duration::from_secs(86400)));
        // The test was just built, on this machine.
        assert!(age() < Duration::from_secs(30 * 86400), "{:?}", age());
    }
}
