//! Random dummy data for `{{$randomX}}` variables (the names Postman users already know).
//! Small built-in word lists: no dependency, a few KB.

const FIRST: &[&str] = &["Alex", "Sam", "Maya", "Noah", "Ava", "Liam", "Emma", "Omar", "Sara", "Ravi", "Nadia", "Leo", "Zara", "Ethan", "Mia", "Arjun", "Lina", "Hugo", "Iris", "Kai", "Rahim", "Tania", "Jonas", "Elena"];
const LAST: &[&str] = &["Smith", "Khan", "Garcia", "Chen", "Roy", "Ahmed", "Muller", "Rossi", "Silva", "Kim", "Patel", "Novak", "Haque", "Brown", "Sato", "Ivanova", "Lopez", "Das", "Wilson", "Moreau"];
const CITY: &[&str] = &["Dhaka", "Berlin", "Toronto", "Tokyo", "Lisbon", "Austin", "Nairobi", "Sydney", "Oslo", "Seoul", "Lima", "Kolkata", "Dublin", "Cairo", "Prague"];
const COUNTRY: &[&str] = &["Bangladesh", "Germany", "Canada", "Japan", "Portugal", "United States", "Kenya", "Australia", "Norway", "South Korea", "Peru", "India", "Ireland", "Egypt", "Czechia"];
const STREET: &[&str] = &["Main St", "Oak Avenue", "Lake Road", "Park Lane", "Hill Street", "River Way", "Station Road", "Elm Drive", "Cedar Court", "Mill Lane"];
const WORDS: &[&str] = &["alpha", "bridge", "cloud", "delta", "ember", "forest", "garden", "harbor", "island", "jungle", "kernel", "lantern", "meadow", "nebula", "orbit", "pixel", "quartz", "river", "signal", "timber", "unity", "vector", "willow", "xenon", "yonder", "zephyr"];
const COMPANY: &[&str] = &["Acme", "Globex", "Initech", "Umbrella", "Stark", "Wayne", "Hooli", "Vandelay", "Soylent", "Tyrell", "Cyberdyne", "Wonka"];
const SUFFIX: &[&str] = &["Inc", "LLC", "Ltd", "Group", "Labs", "Systems", "Co"];
const JOB: &[&str] = &["Software Engineer", "Product Manager", "Designer", "Data Analyst", "QA Engineer", "DevOps Engineer", "Support Lead", "Accountant", "Sales Manager", "CTO"];
const DOMAIN: &[&str] = &["example.com", "example.org", "test.dev", "mail.test", "demo.io"];
const COLOR: &[&str] = &["red", "blue", "green", "orange", "purple", "teal", "yellow", "black", "white", "pink"];
const PRODUCT: &[&str] = &["Chair", "Laptop", "Keyboard", "Lamp", "Backpack", "Mug", "Headphones", "Notebook", "Bottle", "Watch"];
const ADJ: &[&str] = &["Small", "Sleek", "Rustic", "Smart", "Ergonomic", "Handmade", "Modern", "Compact", "Durable", "Classic"];

/// (name, example of what it produces) for autocomplete and docs.
pub const VARIABLES: &[(&str, &str)] = &[
    ("$guid", "UUID v4"), ("$randomUUID", "UUID v4"), ("$timestamp", "Unix seconds"), ("$isoTimestamp", "ISO 8601 time"),
    ("$randomInt", "0–1000"), ("$randomFirstName", "Maya"), ("$randomLastName", "Khan"), ("$randomFullName", "Maya Khan"),
    ("$randomUserName", "maya.khan42"), ("$randomEmail", "maya.khan42@example.com"), ("$randomPassword", "16 chars"),
    ("$randomPhoneNumber", "+1-555-0142"), ("$randomCity", "Berlin"), ("$randomCountry", "Japan"),
    ("$randomStreetAddress", "12 Oak Avenue"), ("$randomZipCode", "40213"), ("$randomCompanyName", "Globex Labs"),
    ("$randomJobTitle", "QA Engineer"), ("$randomWord", "orbit"), ("$randomWords", "three words"),
    ("$randomLoremSentence", "a sentence"), ("$randomLoremParagraph", "a paragraph"), ("$randomAlphaNumeric", "one char"),
    ("$randomBoolean", "true / false"), ("$randomColor", "teal"), ("$randomHexColor", "#3fa2c1"),
    ("$randomIP", "10.0.12.7"), ("$randomIPV6", "IPv6 address"), ("$randomUrl", "https://cloud.example.com"),
    ("$randomDomainName", "example.org"), ("$randomPrice", "42.99"), ("$randomProductName", "Sleek Lamp"),
    ("$randomDatePast", "a past date"), ("$randomDateFuture", "a future date"), ("$randomDateRecent", "last few days"),
    ("$randomAge", "18–80"), ("$randomLatitude", "-12.3456"), ("$randomLongitude", "98.7654"), ("$randomCurrencyCode", "EUR"),
];

fn pick<'a>(r: &mut dyn FnMut() -> u64, list: &'a [&'a str]) -> &'a str {
    list[(r() % list.len() as u64) as usize]
}

fn words(r: &mut dyn FnMut() -> u64, n: usize) -> String {
    (0..n).map(|_| pick(r, WORDS)).collect::<Vec<_>>().join(" ")
}

fn date(ms: u64) -> String {
    super::resolve::iso_time(ms)
}

/// None for an unknown name.
pub fn value(name: &str, r: &mut dyn FnMut() -> u64, now_ms: u64) -> Option<String> {
    let first = |r: &mut dyn FnMut() -> u64| pick(r, FIRST).to_string();
    Some(match name {
        "$randomFirstName" => first(r),
        "$randomLastName" => pick(r, LAST).into(),
        "$randomFullName" => format!("{} {}", pick(r, FIRST), pick(r, LAST)),
        "$randomUserName" => format!("{}.{}{}", pick(r, FIRST).to_lowercase(), pick(r, LAST).to_lowercase(), r() % 100),
        "$randomEmail" | "$randomExampleEmail" => format!("{}.{}{}@{}", pick(r, FIRST).to_lowercase(), pick(r, LAST).to_lowercase(), r() % 100, pick(r, DOMAIN)),
        "$randomPassword" => {
            const A: &[u8] = b"abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789!@#$%";
            (0..16).map(|_| A[(r() % A.len() as u64) as usize] as char).collect()
        }
        "$randomPhoneNumber" => format!("+1-555-{:04}", r() % 10000),
        "$randomCity" => pick(r, CITY).into(),
        "$randomCountry" => pick(r, COUNTRY).into(),
        "$randomStreetAddress" => format!("{} {}", 1 + r() % 999, pick(r, STREET)),
        "$randomZipCode" => format!("{:05}", r() % 100000),
        "$randomCompanyName" => format!("{} {}", pick(r, COMPANY), pick(r, SUFFIX)),
        "$randomJobTitle" => pick(r, JOB).into(),
        "$randomWord" => pick(r, WORDS).into(),
        "$randomWords" => words(r, 3),
        "$randomLoremSentence" => {
            let n = 6 + (r() % 6) as usize;
            let s = words(r, n);
            let mut c = s.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str() + ".").unwrap_or_default()
        }
        "$randomLoremParagraph" => (0..4)
            .map(|_| {
                let n = 6 + (r() % 6) as usize;
                let s = words(r, n);
                let mut c = s.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str() + ".").unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join(" "),
        "$randomAlphaNumeric" => {
            const A: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
            (A[(r() % A.len() as u64) as usize] as char).to_string()
        }
        "$randomBoolean" => (r() % 2 == 0).to_string(),
        "$randomColor" => pick(r, COLOR).into(),
        "$randomHexColor" => format!("#{:06x}", r() % 0x1000000),
        "$randomIP" => format!("{}.{}.{}.{}", 1 + r() % 254, r() % 256, r() % 256, 1 + r() % 254),
        "$randomIPV6" => (0..8).map(|_| format!("{:x}", r() % 0x10000)).collect::<Vec<_>>().join(":"),
        "$randomUrl" => format!("https://{}.{}", pick(r, WORDS), pick(r, DOMAIN)),
        "$randomDomainName" => pick(r, DOMAIN).into(),
        "$randomPrice" => format!("{}.{:02}", 1 + r() % 999, r() % 100),
        "$randomProductName" => format!("{} {}", pick(r, ADJ), pick(r, PRODUCT)),
        "$randomDatePast" => date(now_ms.saturating_sub((1 + r() % 365) * 86_400_000)),
        "$randomDateFuture" => date(now_ms + (1 + r() % 365) * 86_400_000),
        "$randomDateRecent" => date(now_ms.saturating_sub(r() % (5 * 86_400_000))),
        "$randomAge" => (18 + r() % 63).to_string(),
        "$randomLatitude" => format!("{:.4}", (r() % 1_800_000) as f64 / 10_000.0 - 90.0),
        "$randomLongitude" => format!("{:.4}", (r() % 3_600_000) as f64 / 10_000.0 - 180.0),
        "$randomCurrencyCode" => pick(r, &["USD", "EUR", "GBP", "BDT", "JPY", "INR", "CAD", "AUD"]).into(),
        _ => return None,
    })
}
