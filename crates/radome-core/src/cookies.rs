//! RFC 6265 Cookie Jar with host-only scoping, HTTP-date `Expires`, checked `Max-Age`,
//! and zeroized secret cookie values.

use std::net::IpAddr;

use radome_crypto::SecretString;
use time::{Date, Duration, Month, OffsetDateTime, PrimitiveDateTime, Time};

/// RFC 6265bis recommends capping cookie lifetimes at 400 days.
const MAX_AGE_CAP_SECS: i64 = 400 * 24 * 60 * 60;

/// A stored HTTP cookie entry.
///
/// Intentionally does NOT derive `Serialize` or `Deserialize` and implements a custom
/// `Debug` formatter that redacts `value` so raw session cookies never leak into logs
/// or plain-text workspace files.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredCookie {
    pub name: String,
    pub value: SecretString,
    pub domain: String,
    pub host_only: bool,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub expires_at: Option<OffsetDateTime>,
}

impl std::fmt::Debug for StoredCookie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredCookie")
            .field("name", &self.name)
            .field("value", &"[REDACTED]")
            .field("domain", &self.domain)
            .field("host_only", &self.host_only)
            .field("path", &self.path)
            .field("secure", &self.secure)
            .field("http_only", &self.http_only)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// In-memory Cookie Jar scoped per workspace/environment.
///
/// Intentionally omits `Serialize`/`Deserialize` to avoid accidentally persisting
/// raw session cookies to disk in plaintext.
#[derive(Debug, Default, Clone)]
pub struct CookieJar {
    cookies: Vec<StoredCookie>,
}

impl CookieJar {
    /// Parses a `Set-Cookie` header value for `(request_host, request_path)` and stores it.
    pub fn store_set_cookie(
        &mut self,
        request_host: &str,
        request_path: &str,
        set_cookie_header: &str,
        now: OffsetDateTime,
    ) {
        let mut parts = set_cookie_header.split(';').map(str::trim);
        let Some(first) = parts.next() else {
            return;
        };
        let Some((name, value)) = first.split_once('=') else {
            return;
        };
        let name = name.trim();
        if name.is_empty() {
            return;
        }

        let canonical_host = request_host.trim().to_ascii_lowercase();
        if canonical_host.is_empty() {
            return;
        }

        let mut domain = canonical_host.clone();
        let mut host_only = true;
        let mut path = default_cookie_path(request_path);
        let mut secure = false;
        let mut http_only = false;
        let mut max_age_expires: Option<OffsetDateTime> = None;
        let mut expires_attr: Option<OffsetDateTime> = None;

        for attr in parts {
            if attr.eq_ignore_ascii_case("secure") {
                secure = true;
            } else if attr.eq_ignore_ascii_case("httponly") {
                http_only = true;
            } else if let Some((k, v)) = attr.split_once('=') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim();
                match key.as_str() {
                    "domain" => {
                        let cleaned = val.trim_start_matches('.').to_ascii_lowercase();
                        if !cleaned.is_empty() {
                            // RFC 6265 §5.3 step 6: reject cross-domain cookies,
                            // IP-address domain attributes (unless exact host), and
                            // bare single-label TLDs.
                            if !cleaned.contains('.') || !domain_matches(&canonical_host, &cleaned)
                            {
                                return;
                            }
                            domain = cleaned;
                            host_only = false;
                        }
                    }
                    "path" if val.starts_with('/') => {
                        val.clone_into(&mut path);
                    }
                    "max-age" => {
                        if let Ok(secs) = val.parse::<i64>() {
                            if secs <= 0 {
                                // Max-Age <= 0 expires the cookie immediately,
                                // removing any existing cookie below.
                                max_age_expires = Some(now);
                            } else {
                                // Clamp and use checked arithmetic so untrusted
                                // huge values cannot panic.
                                let capped = secs.min(MAX_AGE_CAP_SECS);
                                max_age_expires = now.checked_add(Duration::seconds(capped));
                            }
                        }
                    }
                    "expires" => {
                        if let Some(parsed) = parse_http_date(val) {
                            let capped = match now.checked_add(Duration::seconds(MAX_AGE_CAP_SECS))
                            {
                                Some(max_exp) if parsed > max_exp => max_exp,
                                _ => parsed,
                            };
                            expires_attr = Some(capped);
                        }
                    }
                    _ => {}
                }
            }
        }

        // RFC 6265 §5.3 step 3: Max-Age takes precedence over Expires.
        let expires_at = max_age_expires.or(expires_attr);

        self.cookies
            .retain(|c| !(c.name == name && c.domain == domain && c.path == path));

        if expires_at.is_none_or(|exp| exp > now) {
            self.cookies.push(StoredCookie {
                name: name.to_owned(),
                value: SecretString::new(value.trim().to_owned()),
                domain,
                host_only,
                path,
                secure,
                http_only,
                expires_at,
            });
        }
    }

    /// Builds the `Cookie` request header value matching `(scheme, host, path)`.
    ///
    /// Returns a `SecretString` so raw cookie values are zeroized on drop.
    pub fn cookie_header_for(
        &self,
        is_https: bool,
        host: &str,
        path: &str,
        now: OffsetDateTime,
    ) -> Option<SecretString> {
        let host_lower = host.trim().to_ascii_lowercase();
        let mut matched: Vec<&StoredCookie> = self
            .cookies
            .iter()
            .filter(|c| {
                let host_ok = if c.host_only {
                    host_lower == c.domain
                } else {
                    domain_matches(&host_lower, &c.domain)
                };
                c.expires_at.is_none_or(|exp| exp > now)
                    && (!c.secure || is_https)
                    && host_ok
                    && path_matches(path, &c.path)
            })
            .collect();

        if matched.is_empty() {
            return None;
        }

        // RFC 6265 §5.4 step 2: longer paths are listed earlier.
        matched.sort_by_key(|a| std::cmp::Reverse(a.path.len()));

        let mut out = SecretString::new(String::new());
        for (idx, cookie) in matched.iter().enumerate() {
            if idx > 0 {
                out.push_str("; ");
            }
            out.push_str(&cookie.name);
            out.push('=');
            out.push_str(cookie.value.as_str());
        }
        Some(out)
    }

    /// Returns a read-only view of stored cookies (values remain wrapped in `SecretString`).
    pub fn cookies(&self) -> &[StoredCookie] {
        &self.cookies
    }

    /// Inserts or replaces a cookie matching `(name, domain, path)`.
    pub fn upsert_cookie(&mut self, mut cookie: StoredCookie) {
        cookie.domain = cookie
            .domain
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase();
        if !cookie.path.starts_with('/') {
            cookie.path = format!("/{}", cookie.path.trim());
        }
        self.cookies.retain(|c| {
            !(c.name == cookie.name && c.domain == cookie.domain && c.path == cookie.path)
        });
        self.cookies.push(cookie);
    }

    /// Removes a cookie matching `(domain, path, name)`. Returns `true` if one was removed.
    pub fn remove_cookie(&mut self, domain: &str, path: &str, name: &str) -> bool {
        let domain_norm = domain.trim().trim_start_matches('.').to_ascii_lowercase();
        let before = self.cookies.len();
        self.cookies
            .retain(|c| !(c.domain == domain_norm && c.path == path && c.name == name));
        self.cookies.len() != before
    }

    pub fn clear(&mut self) {
        self.cookies.clear();
    }

    pub fn len(&self) -> usize {
        self.cookies.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cookies.is_empty()
    }
}

fn default_cookie_path(request_path: &str) -> String {
    if !request_path.starts_with('/') {
        return "/".to_owned();
    }
    match request_path.rfind('/') {
        Some(0) | None => "/".to_owned(),
        Some(idx) => request_path[..idx].to_owned(),
    }
}

fn domain_matches(host: &str, cookie_domain: &str) -> bool {
    let h = host.to_ascii_lowercase();
    let d = cookie_domain.to_ascii_lowercase();
    if h == d {
        return true;
    }
    // RFC 6265 §5.1.3: IP addresses never subdomain-match.
    let stripped_host = h.trim_start_matches('[').trim_end_matches(']');
    if stripped_host.parse::<IpAddr>().is_ok() {
        return false;
    }
    h.ends_with(&format!(".{d}"))
}

fn path_matches(request_path: &str, cookie_path: &str) -> bool {
    if request_path == cookie_path {
        return true;
    }
    if request_path.starts_with(cookie_path) {
        return cookie_path.ends_with('/')
            || request_path.as_bytes().get(cookie_path.len()) == Some(&b'/');
    }
    false
}

/// Parses RFC 6265 §5.1.1 / RFC 7231 HTTP-date formats (`IMF-fixdate`, `RFC 850`, `asctime`).
pub fn parse_http_date(input: &str) -> Option<OffsetDateTime> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Strip optional leading weekday prefix ("Sun, " / "Sunday, " / "Sun ").
    let rest = if let Some((_, after_comma)) = trimmed.split_once(',') {
        after_comma.trim()
    } else {
        let mut iter = trimmed.split_whitespace();
        let first = iter.next()?;
        if is_weekday_token(first) {
            trimmed[first.len()..].trim()
        } else {
            trimmed
        }
    };

    let tokens: Vec<&str> = rest.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }

    // Format 1: IMF-fixdate (`06 Nov 1994 08:49:37 GMT`)
    if tokens.len() >= 4
        && let Ok(day) = tokens[0].parse::<u8>()
        && let Some(month) = parse_month(tokens[1])
        && let Some(year) = parse_year(tokens[2])
        && let Some((hour, minute, second)) = parse_hms(tokens[3])
    {
        return build_utc_datetime(year, month, day, hour, minute, second);
    }

    // Format 2: RFC 850 / Netscape hyphenated (`06-Nov-94 08:49:37 GMT` or `06-Nov-1994 08:49:37 GMT`)
    if tokens.len() >= 2 && tokens[0].contains('-') {
        let date_parts: Vec<&str> = tokens[0].split('-').collect();
        if date_parts.len() == 3
            && let Ok(day) = date_parts[0].parse::<u8>()
            && let Some(month) = parse_month(date_parts[1])
            && let Some(year) = parse_year(date_parts[2])
            && let Some((hour, minute, second)) = parse_hms(tokens[1])
        {
            return build_utc_datetime(year, month, day, hour, minute, second);
        }
    }

    // Format 3: ANSI C asctime (`Nov  6 08:49:37 1994`)
    if tokens.len() >= 4
        && let Some(month) = parse_month(tokens[0])
        && let Ok(day) = tokens[1].parse::<u8>()
        && let Some((hour, minute, second)) = parse_hms(tokens[2])
        && let Some(year) = parse_year(tokens[3])
    {
        return build_utc_datetime(year, month, day, hour, minute, second);
    }

    None
}

fn is_weekday_token(token: &str) -> bool {
    matches!(
        token.to_ascii_lowercase().as_str(),
        "mon"
            | "tue"
            | "wed"
            | "thu"
            | "fri"
            | "sat"
            | "sun"
            | "monday"
            | "tuesday"
            | "wednesday"
            | "thursday"
            | "friday"
            | "saturday"
            | "sunday"
    )
}

fn parse_month(token: &str) -> Option<Month> {
    let prefix = token.get(..3)?;
    match prefix.to_ascii_lowercase().as_str() {
        "jan" => Some(Month::January),
        "feb" => Some(Month::February),
        "mar" => Some(Month::March),
        "apr" => Some(Month::April),
        "may" => Some(Month::May),
        "jun" => Some(Month::June),
        "jul" => Some(Month::July),
        "aug" => Some(Month::August),
        "sep" => Some(Month::September),
        "oct" => Some(Month::October),
        "nov" => Some(Month::November),
        "dec" => Some(Month::December),
        _ => None,
    }
}

fn parse_year(token: &str) -> Option<i32> {
    if !(token.len() == 2 || token.len() == 4) || !token.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let raw = token.parse::<i32>().ok()?;
    let year = match raw {
        0..=69 => 2000 + raw,
        70..=99 => 1900 + raw,
        y => y,
    };
    if year < 1601 { None } else { Some(year) }
}

fn parse_hms(token: &str) -> Option<(u8, u8, u8)> {
    let parts: Vec<&str> = token.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let h = parts[0].parse::<u8>().ok()?;
    let m = parts[1].parse::<u8>().ok()?;
    let s = parts[2].parse::<u8>().ok()?;
    Some((h, m, s))
}

fn build_utc_datetime(
    year: i32,
    month: Month,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
) -> Option<OffsetDateTime> {
    let date = Date::from_calendar_date(year, month, day).ok()?;
    let time = Time::from_hms(hour, minute, second).ok()?;
    Some(PrimitiveDateTime::new(date, time).assume_utc())
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn cookie_jar_respects_domain_path_and_secure() {
        let mut jar = CookieJar::default();
        let now = OffsetDateTime::now_utc();
        jar.store_set_cookie(
            "api.example.test",
            "/v1/auth",
            "sid=secret123; Domain=example.test; Path=/v1; Secure; HttpOnly",
            now,
        );

        assert_eq!(
            jar.cookie_header_for(true, "api.example.test", "/v1/users", now)
                .as_deref()
                .map(String::as_str),
            Some("sid=secret123")
        );
        // Domain-scoped cookie also matches sibling subdomains.
        assert_eq!(
            jar.cookie_header_for(true, "sub.example.test", "/v1/users", now)
                .as_deref()
                .map(String::as_str),
            Some("sid=secret123")
        );
        // Blocked on plain HTTP due to Secure flag.
        assert!(
            jar.cookie_header_for(false, "api.example.test", "/v1/users", now)
                .is_none()
        );
        // Blocked on unrelated path.
        assert!(
            jar.cookie_header_for(true, "api.example.test", "/v2/users", now)
                .is_none()
        );
    }

    #[test]
    fn cookie_jar_host_only_does_not_leak_to_subdomains() {
        let mut jar = CookieJar::default();
        let now = datetime!(2026-12-20 12:00 UTC);
        // Set-Cookie omits `Domain=` -> host-only per RFC 6265 §5.3!
        jar.store_set_cookie(
            "example.test",
            "/",
            "host_sid=topsecret; Path=/; Secure",
            now,
        );

        assert!(jar.cookies()[0].host_only);
        assert_eq!(
            jar.cookie_header_for(true, "example.test", "/", now)
                .as_deref()
                .map(String::as_str),
            Some("host_sid=topsecret")
        );
        // MUST NOT be sent to any subdomain!
        assert!(
            jar.cookie_header_for(true, "sub.example.test", "/", now)
                .is_none()
        );
        assert!(
            jar.cookie_header_for(true, "a.b.example.test", "/", now)
                .is_none()
        );
    }

    #[test]
    fn cookie_jar_rejects_cross_domain_and_tld_cookies() {
        let mut jar = CookieJar::default();
        let now = datetime!(2026-12-20 12:00 UTC);

        // Cross-domain attempt must be ignored entirely.
        jar.store_set_cookie("api.example.test", "/", "evil=1; Domain=other.test", now);
        assert!(jar.is_empty());

        // Single-label TLD must be rejected.
        jar.store_set_cookie("api.example.test", "/", "tld=1; Domain=test", now);
        assert!(jar.is_empty());
    }

    #[test]
    fn cookie_jar_debug_redacts_secret_values() {
        let mut jar = CookieJar::default();
        let now = datetime!(2026-12-20 12:00 UTC);
        jar.store_set_cookie(
            "api.example.test",
            "/",
            "session=super_secret_cookie_value_999",
            now,
        );
        let debug_jar = format!("{jar:?}");
        let debug_cookie = format!("{:?}", jar.cookies()[0]);
        assert!(!debug_jar.contains("super_secret_cookie_value_999"));
        assert!(!debug_cookie.contains("super_secret_cookie_value_999"));
        assert!(debug_cookie.contains("[REDACTED]"));
    }

    #[test]
    fn cookie_jar_expires_http_date_and_max_age_precedence() {
        let now = datetime!(2026-12-20 12:00 UTC);
        let mut jar = CookieJar::default();

        // IMF-fixdate in the future.
        jar.store_set_cookie(
            "api.example.test",
            "/",
            "a=1; Expires=Mon, 21 Dec 2026 12:00:00 GMT",
            now,
        );
        assert_eq!(
            jar.cookies()[0].expires_at,
            Some(datetime!(2026-12-21 12:00 UTC))
        );
        assert_eq!(
            jar.cookie_header_for(true, "api.example.test", "/", now)
                .as_deref()
                .map(String::as_str),
            Some("a=1")
        );
        assert!(
            jar.cookie_header_for(
                true,
                "api.example.test",
                "/",
                datetime!(2026-12-21 12:00:01 UTC)
            )
            .is_none()
        );

        // Past Expires deletes existing cookie.
        jar.store_set_cookie(
            "api.example.test",
            "/",
            "a=; Expires=Thu, 01 Jan 1970 00:00:00 GMT",
            now,
        );
        assert!(jar.is_empty());

        // RFC 850 2-digit year and asctime formats parse cleanly.
        assert_eq!(
            parse_http_date("Sunday, 06-Nov-94 08:49:37 GMT"),
            Some(datetime!(1994-11-06 08:49:37 UTC))
        );
        assert_eq!(
            parse_http_date("Sun Nov  6 08:49:37 1994"),
            Some(datetime!(1994-11-06 08:49:37 UTC))
        );
        assert_eq!(
            parse_http_date("Mon, 21-Dec-26 12:00:00 GMT"),
            Some(datetime!(2026-12-21 12:00:00 UTC))
        );

        // Max-Age takes precedence over Expires (even when Expires is in the past).
        jar.store_set_cookie(
            "api.example.test",
            "/",
            "b=2; Expires=Thu, 01 Jan 1970 00:00:00 GMT; Max-Age=300",
            now,
        );
        assert_eq!(jar.len(), 1);
        assert_eq!(
            jar.cookies()[0].expires_at,
            Some(now + Duration::seconds(300))
        );
    }

    #[test]
    fn cookie_jar_expires_non_ascii_month_does_not_panic() {
        let now = datetime!(2026-12-20 12:00 UTC);
        assert_eq!(parse_http_date("06 éé 2026 12:00:00 GMT"), None);
        assert_eq!(parse_http_date("06 日本語 2026 12:00:00 GMT"), None);

        let mut jar = CookieJar::default();
        jar.store_set_cookie(
            "api.example.test",
            "/",
            "a=1; Expires=06 éé 2026 12:00:00 GMT",
            now,
        );
        assert_eq!(jar.len(), 1);
        assert_eq!(jar.cookies()[0].expires_at, None);
    }

    #[test]
    fn cookie_jar_max_age_overflow_is_clamped_without_panic() {
        let now = OffsetDateTime::UNIX_EPOCH;
        let cap = Duration::seconds(MAX_AGE_CAP_SECS);

        for raw in ["9223372036854775807", "999999999999"] {
            let mut jar = CookieJar::default();
            jar.store_set_cookie(
                "api.example.test",
                "/",
                &format!("sid=value; Max-Age={raw}"),
                now,
            );
            assert_eq!(jar.len(), 1);
            assert_eq!(jar.cookies[0].expires_at, Some(now + cap));
            assert_eq!(
                jar.cookie_header_for(true, "api.example.test", "/", now)
                    .as_deref()
                    .map(String::as_str),
                Some("sid=value")
            );
        }
    }

    #[test]
    fn cookie_jar_max_age_zero_and_negative_remove_cookie() {
        let now = OffsetDateTime::UNIX_EPOCH;
        let mut jar = CookieJar::default();

        jar.store_set_cookie("api.example.test", "/", "sid=value; Max-Age=60", now);
        assert_eq!(jar.len(), 1);
        jar.store_set_cookie("api.example.test", "/", "sid=; Max-Age=0", now);
        assert_eq!(jar.len(), 0);

        jar.store_set_cookie("api.example.test", "/", "sid=value; Max-Age=60", now);
        assert_eq!(jar.len(), 1);
        jar.store_set_cookie("api.example.test", "/", "sid=; Max-Age=-1", now);
        assert_eq!(jar.len(), 0);

        jar.store_set_cookie(
            "api.example.test",
            "/",
            "sid=; Max-Age=-9223372036854775808",
            now,
        );
        assert_eq!(jar.len(), 0);
    }

    #[test]
    fn cookie_jar_max_age_normal_sets_expiry() {
        let now = OffsetDateTime::UNIX_EPOCH;
        let mut jar = CookieJar::default();
        jar.store_set_cookie("api.example.test", "/", "sid=value; Max-Age=120", now);
        assert_eq!(jar.len(), 1);
        assert_eq!(
            jar.cookies[0].expires_at,
            Some(now + Duration::seconds(120))
        );
        assert_eq!(
            jar.cookie_header_for(true, "api.example.test", "/", now + Duration::seconds(119))
                .as_deref()
                .map(String::as_str),
            Some("sid=value")
        );
        assert!(
            jar.cookie_header_for(true, "api.example.test", "/", now + Duration::seconds(121))
                .is_none()
        );
    }
}
