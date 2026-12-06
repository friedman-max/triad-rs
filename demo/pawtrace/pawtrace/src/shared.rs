//! Types that several aggregates and views share.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A shop category.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
pub enum Category {
    /// Dog food, toys and beds.
    #[default]
    Dog,
    /// Cat food, toys and litter.
    Cat,
    /// Aquariums and fish food.
    Fish,
    /// Cages, seed and toys.
    Bird,
    /// Rabbits, guinea pigs, hamsters.
    SmallPets,
}

impl Category {
    /// Every category, in shop order.
    pub const ALL: [Category; 5] = [
        Category::Dog,
        Category::Cat,
        Category::Fish,
        Category::Bird,
        Category::SmallPets,
    ];

    /// The URL slug (`small-pets`).
    #[must_use]
    pub fn slug(self) -> &'static str {
        match self {
            Category::Dog => "dog",
            Category::Cat => "cat",
            Category::Fish => "fish",
            Category::Bird => "bird",
            Category::SmallPets => "small-pets",
        }
    }

    /// The label (`Small pets`).
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Category::Dog => "Dog",
            Category::Cat => "Cat",
            Category::Fish => "Fish",
            Category::Bird => "Bird",
            Category::SmallPets => "Small pets",
        }
    }

    /// The category for a slug.
    #[must_use]
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.slug() == slug)
    }
}

/// One line of a cart or an order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Line {
    /// Product SKU.
    pub sku: String,
    /// Product name when it was reserved.
    pub name: String,
    /// Unit price in cents when it was reserved.
    pub unit_cents: u64,
    /// Quantity.
    pub qty: u32,
}

impl Line {
    /// `unit_cents * qty`.
    #[must_use]
    pub fn total_cents(&self) -> u64 {
        self.unit_cents.saturating_mul(u64::from(self.qty))
    }
}

/// How an order reaches the customer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Delivery {
    /// Free over $49, otherwise $5.99. Three to five days.
    #[default]
    Standard,
    /// $12.00, next day.
    Express,
    /// Free, from the YVR-1 store.
    Pickup,
}

/// Orders at or above this subtotal ship free with standard delivery.
pub const FREE_SHIPPING_CENTS: u64 = 4_900;

impl Delivery {
    /// Shipping for a subtotal.
    #[must_use]
    pub fn shipping_cents(self, subtotal_cents: u64) -> u64 {
        match self {
            Delivery::Standard if subtotal_cents >= FREE_SHIPPING_CENTS => 0,
            Delivery::Standard => 599,
            Delivery::Express => 1_200,
            Delivery::Pickup => 0,
        }
    }

    /// The label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Delivery::Standard => "Standard",
            Delivery::Express => "Express",
            Delivery::Pickup => "Pick up at YVR-1",
        }
    }
}

/// `$1,284.50` from cents.
#[must_use]
pub fn money(cents: u64) -> String {
    let whole = (cents / 100).to_string();
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    format!("${grouped}.{:02}", cents % 100)
}

/// `1284.50` from cents, for a price field. No currency sign and no grouping.
#[must_use]
pub fn dollar_input(cents: u64) -> String {
    format!("{}.{:02}", cents / 100, cents % 100)
}

/// Cents from a dollar amount such as `12.50`, `12.5` or `12`.
///
/// More than two decimal places, a sign, or any other character is not a price.
#[must_use]
pub fn cents_from_dollars(text: &str) -> Option<u64> {
    let text = text.trim();
    if text.is_empty() || text.starts_with(['+', '-']) {
        return None;
    }
    let (whole, frac) = match text.split_once('.') {
        Some((whole, frac)) => (whole, frac),
        None => (text, ""),
    };
    if whole.is_empty()
        || !whole.bytes().all(|byte| byte.is_ascii_digit())
        || frac.len() > 2
        || !frac.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let dollars: u64 = whole.parse().ok()?;
    let cents: u64 = match frac.len() {
        0 => 0,
        1 => frac.parse::<u64>().ok()?.checked_mul(10)?,
        2 => frac.parse().ok()?,
        _ => return None,
    };
    dollars.checked_mul(100)?.checked_add(cents)
}

/// One day in milliseconds.
pub const DAY_MS: i64 = 86_400_000;

/// `2026-12-05` for a time in ms since the Unix epoch (UTC).
#[must_use]
pub fn day_of(ms: i64) -> String {
    let days = ms.div_euclid(DAY_MS);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Days since the epoch for a `YYYY-MM-DD` date, if it is one.
#[must_use]
pub fn parse_day(text: &str) -> Option<i64> {
    let mut parts = text.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some()
        || !(1..=12).contains(&m)
        || !(1..=31).contains(&d)
        || !(2000..=2100).contains(&y)
    {
        return None;
    }
    let days = days_from_civil(y, m, d);
    (civil_from_days(days) == (y, m, d)).then_some(days)
}

// Howard Hinnant's civil calendar algorithms.
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(m);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let m = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// True for a plausible email address: one `@`, text on both sides, a dot in the domain.
#[must_use]
pub fn is_email(text: &str) -> bool {
    let text = text.trim();
    match text.split_once('@') {
        Some((user, domain)) => {
            !user.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && !text.contains(' ')
                && !domain.contains('@')
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_round_trip() {
        assert_eq!(day_of(0), "1970-01-01");
        assert_eq!(day_of(1_764_892_800_000), "2025-12-05");
        let days = parse_day("2026-12-05").expect("a date");
        assert_eq!(day_of(days * DAY_MS), "2026-12-05");
        assert_eq!(parse_day("2026-02-30"), None);
        assert_eq!(parse_day("soon"), None);
    }

    #[test]
    fn money_groups_thousands() {
        assert_eq!(money(128_450), "$1,284.50");
        assert_eq!(money(5), "$0.05");
        assert_eq!(dollar_input(1_250), "12.50");
        assert_eq!(cents_from_dollars("12.50"), Some(1_250));
        assert_eq!(cents_from_dollars("12.5"), Some(1_250));
        assert_eq!(cents_from_dollars("12"), Some(1_200));
        assert_eq!(cents_from_dollars("0"), Some(0));
        assert_eq!(cents_from_dollars("12.999"), None);
        assert_eq!(cents_from_dollars("-1.00"), None);
        assert_eq!(cents_from_dollars("free"), None);
    }

    #[test]
    fn emails() {
        assert!(is_email("maya@example.com"));
        assert!(!is_email("maya@example"));
        assert!(!is_email("maya example.com"));
    }
}
