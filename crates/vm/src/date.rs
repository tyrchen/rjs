//! Date object implementation for the ECMAScript Date built-in.
//!
//! Provides all date arithmetic, parsing, formatting and accessor methods
//! required by the spec. The algorithms are ported from QuickJS's
//! `quickjs.c` date implementation which faithfully follows ECMA-262
//! §21.4. All time values are `f64` milliseconds since the Unix epoch.

use std::time::SystemTime;

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

/// Maximum valid time value: ±8.64e15 ms (spec §21.4.1.1).
const MAX_TIME_VAL: f64 = 8.64e15;

const MS_PER_DAY: i64 = 86_400_000;
const MS_PER_HOUR: i64 = 3_600_000;
const MS_PER_MINUTE: i64 = 60_000;
const MS_PER_SECOND: i64 = 1_000;

const MONTH_DAYS: [i32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
const MONTH_NAMES: &[u8; 36] = b"JanFebMarAprMayJunJulAugSepOctNovDec";
const DAY_NAMES: &[u8; 21] = b"SunMonTueWedThuFriSat";

// ---------------------------------------------------------------------------
// Low-level integer math helpers (ported from QuickJS)
// ---------------------------------------------------------------------------

/// Positive modulo: result is always in `[0, b)`.
fn math_mod(a: i64, b: i64) -> i64 {
    let m = a % b;
    m + i64::from(m < 0) * b
}

/// Integer division rounding toward negative infinity.
fn floor_div(a: i64, b: i64) -> i64 {
    let m = a % b;
    (a - (m + i64::from(m < 0) * b)) / b
}

/// Number of days from the epoch (1970-01-01) to the start of year `y`.
fn days_from_year(y: i64) -> i64 {
    365 * (y - 1970) + floor_div(y - 1969, 4) - floor_div(y - 1901, 100) + floor_div(y - 1601, 400)
}

/// Number of days in year `y`.
fn days_in_year(y: i64) -> i64 {
    365 + i64::from(y % 4 == 0) - i64::from(y % 100 == 0) + i64::from(y % 400 == 0)
}

/// Given a day count from the epoch, return the year and update `days` to be
/// the day-of-year (0-based).
fn year_from_days(days: &mut i64) -> i64 {
    let d = *days;
    let mut y = floor_div(d * 10000, 3652425) + 1970;
    loop {
        let d1 = d - days_from_year(y);
        if d1 < 0 {
            y -= 1;
        } else {
            let nd = days_in_year(y);
            if d1 < nd {
                *days = d1;
                return y;
            }
            y += 1;
        }
    }
}

// ---------------------------------------------------------------------------
// Date field decomposition / recomposition
// ---------------------------------------------------------------------------

/// Date fields: [year, month(0-based), day(1-based), hours, minutes, seconds, ms, weekday(0=Sun),
/// tz_offset_min]
pub type DateFields = [f64; 9];

/// Decompose a time value (ms since epoch) into calendar fields.
///
/// `is_local`: if true, adjust for the local timezone.
/// `force`: if true, return zeroed fields even for NaN (used by setters).
///
/// Returns `true` if the time value was valid, `false` for NaN.
pub fn get_date_fields(tv: f64, fields: &mut DateFields, is_local: bool, force: bool) -> bool {
    if tv.is_nan() {
        if force {
            *fields = [0.0; 9];
        }
        return false;
    }

    #[allow(clippy::cast_possible_truncation)]
    let mut d: i64 = tv as i64;
    let mut tz: i64 = 0;
    if is_local {
        tz = -i64::from(get_timezone_offset(d));
        d += tz * MS_PER_MINUTE;
    }

    let h_rem = math_mod(d, MS_PER_DAY);
    let mut day_count = (d - h_rem) / MS_PER_DAY;
    let ms = h_rem % MS_PER_SECOND;
    let after_ms = (h_rem - ms) / MS_PER_SECOND;
    let s = after_ms % 60;
    let after_s = (after_ms - s) / 60;
    let m = after_s % 60;
    let h = (after_s - m) / 60;
    let wd = math_mod(day_count + 4, 7); // 1970-01-01 was Thursday (4)

    let y = year_from_days(&mut day_count);

    let mut month = 0i64;
    for i in 0..11 {
        let mut md = i64::from(MONTH_DAYS[i as usize]);
        if i == 1 {
            md += days_in_year(y) - 365;
        }
        if day_count < md {
            month = i;
            break;
        }
        day_count -= md;
        month = i + 1;
    }

    fields[0] = y as f64;
    fields[1] = month as f64;
    fields[2] = (day_count + 1) as f64;
    fields[3] = h as f64;
    fields[4] = m as f64;
    fields[5] = s as f64;
    fields[6] = ms as f64;
    fields[7] = wd as f64;
    fields[8] = tz as f64;
    true
}

/// Recompose calendar fields into a time value (ms since epoch).
///
/// `is_local`: if true, adjust result from local to UTC.
pub fn set_date_fields(fields: &[f64; 7], is_local: bool) -> f64 {
    let y = fields[0];
    let m = fields[1];
    let dt = fields[2];

    let ym = y + (m / 12.0).floor();
    let mut mn = m % 12.0;
    if mn < 0.0 {
        mn += 12.0;
    }

    if !(-271_821.0..=275_760.0).contains(&ym) {
        return f64::NAN;
    }

    #[allow(clippy::cast_possible_truncation)]
    let yi = ym as i64;
    #[allow(clippy::cast_possible_truncation)]
    let mi = mn as i64;

    let mut days = days_from_year(yi);
    for i in 0..mi {
        days += i64::from(MONTH_DAYS[i as usize]);
        if i == 1 {
            days += days_in_year(yi) - 365;
        }
    }
    let day = days as f64 + dt - 1.0;

    // MakeTime
    let h = fields[3];
    let min = fields[4];
    let s = fields[5];
    let milli = fields[6];

    let time =
        h * MS_PER_HOUR as f64 + min * MS_PER_MINUTE as f64 + s * MS_PER_SECOND as f64 + milli;

    // MakeDate
    let tv = day * MS_PER_DAY as f64 + time;
    if !tv.is_finite() {
        return f64::NAN;
    }

    // Adjust for local time
    if is_local {
        #[allow(clippy::cast_possible_truncation)]
        let ti = if tv < i64::MIN as f64 {
            i64::MIN
        } else if tv >= i64::MAX as f64 {
            i64::MAX
        } else {
            tv as i64
        };
        let offset = get_timezone_offset(ti);
        let adjusted = tv + f64::from(offset) * MS_PER_MINUTE as f64;
        return time_clip(adjusted);
    }

    time_clip(tv)
}

/// Clamp a time value to the valid range or NaN (spec §21.4.1.14 `TimeClip`).
pub fn time_clip(t: f64) -> f64 {
    if (-MAX_TIME_VAL..=MAX_TIME_VAL).contains(&t) {
        t.trunc() + 0.0 // convert -0 to +0
    } else {
        f64::NAN
    }
}

// ---------------------------------------------------------------------------
// Timezone
// ---------------------------------------------------------------------------

// POSIX bindings for timezone computation (avoids libc crate dependency).
#[repr(C)]
struct CTm {
    tm_sec: i32,
    tm_min: i32,
    tm_hour: i32,
    tm_mday: i32,
    tm_mon: i32,
    tm_year: i32,
    tm_wday: i32,
    tm_yday: i32,
    tm_isdst: i32,
    tm_gmtoff: i64,
    tm_zone: *const i8,
}

unsafe extern "C" {
    fn localtime_r(timep: *const i64, result: *mut CTm) -> *mut CTm;
}

/// Get the local timezone offset in minutes for a given UTC time value (in ms).
///
/// Uses POSIX `localtime_r` on Unix/macOS. Supports `RJS_TZ_OFFSET` env var
/// for test determinism (value is offset in minutes, e.g. "0" for UTC).
#[allow(clippy::cast_possible_truncation)]
pub fn get_timezone_offset(time_ms: i64) -> i32 {
    // Check for test override
    if let Ok(val) = std::env::var("RJS_TZ_OFFSET")
        && let Ok(offset) = val.parse::<i32>()
    {
        return offset;
    }

    let time_s = time_ms / MS_PER_SECOND;

    let mut tm = unsafe { std::mem::zeroed::<CTm>() };
    let result = unsafe { localtime_r(&time_s, &mut tm) };
    if result.is_null() {
        return 0;
    }
    -(tm.tm_gmtoff as i32) / 60
}

// ---------------------------------------------------------------------------
// Date.now()
// ---------------------------------------------------------------------------

/// Return current time in milliseconds since Unix epoch.
pub fn date_now() -> f64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_millis() as f64)
}

// ---------------------------------------------------------------------------
// Date constructor helpers
// ---------------------------------------------------------------------------

/// Construct a Date from N >= 2 numeric arguments (year, month, date?, hours?, mins?, secs?, ms?).
///
/// The `year` argument has the 0-99 → 1900-1999 fixup per spec.
pub fn construct_from_fields(args: &[f64]) -> f64 {
    let mut fields = [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    let n = args.len().min(7);
    for i in 0..n {
        let a = args[i];
        if !a.is_finite() {
            return f64::NAN;
        }
        fields[i] = a.trunc();
    }
    // year 0-99 → 1900-1999
    if fields[0] >= 0.0 && fields[0] < 100.0 {
        fields[0] += 1900.0;
    }
    set_date_fields(&fields, true) // local time
}

/// Construct a Date.UTC from N >= 1 numeric arguments.
pub fn construct_utc(args: &[f64]) -> f64 {
    if args.is_empty() {
        return f64::NAN;
    }
    let mut fields = [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    let n = args.len().min(7);
    for i in 0..n {
        let a = args[i];
        if !a.is_finite() {
            return f64::NAN;
        }
        fields[i] = a.trunc();
    }
    if fields[0] >= 0.0 && fields[0] < 100.0 {
        fields[0] += 1900.0;
    }
    set_date_fields(&fields, false) // UTC
}

// ---------------------------------------------------------------------------
// Getter dispatch
// ---------------------------------------------------------------------------

/// Get a single date field from a time value.
///
/// `field_index`: 0=year, 1=month, 2=date, 3=hours, 4=minutes, 5=seconds, 6=ms, 7=day(weekday)
/// `is_local`: whether to use local time
pub fn get_field(tv: f64, field_index: usize, is_local: bool) -> f64 {
    let mut fields = [0.0; 9];
    if !get_date_fields(tv, &mut fields, is_local, false) {
        return f64::NAN;
    }
    fields[field_index]
}

// ---------------------------------------------------------------------------
// Setter dispatch
// ---------------------------------------------------------------------------

/// Set one or more date fields starting at `first_field` through `end_field`.
///
/// `first_field` / `end_field`: field indices [0..7)
/// `is_local`: local or UTC context
/// `tv`: current time value
/// `args`: new values for fields `first_field .. first_field + args.len()`
///
/// Returns the new time value after setting.
pub fn set_fields(
    tv: f64,
    first_field: usize,
    end_field: usize,
    is_local: bool,
    args: &[f64],
) -> f64 {
    // setFullYear (first_field == 0) is unique in spec §21.4.4.21:
    //   "If t is NaN, let t be +0; otherwise let t be LocalTime(t)."
    // The fallback +0 is *NOT* run through LocalTime, so reading
    // MonthFromTime / DateFromTime / etc. from it should treat the
    // value as UTC (is_local=false). Other setters propagate NaN.
    let nan_to_epoch = first_field == 0 && tv.is_nan();
    let effective_tv = if nan_to_epoch { 0.0 } else { tv };
    let read_local = if nan_to_epoch { false } else { is_local };
    let mut fields = [0.0; 9];
    let valid = get_date_fields(effective_tv, &mut fields, read_local, false);

    let n = args.len().min(end_field - first_field);
    let mut all_finite = valid;
    for i in 0..n {
        let a = args[i];
        if !a.is_finite() {
            all_finite = false;
        }
        fields[first_field + i] = a.trunc();
    }

    if !all_finite {
        return f64::NAN;
    }

    if args.is_empty() {
        return f64::NAN;
    }

    // Repack fields[0..7] into a 7-element array for set_date_fields
    let repack: [f64; 7] = [
        fields[0], fields[1], fields[2], fields[3], fields[4], fields[5], fields[6],
    ];
    set_date_fields(&repack, is_local)
}

// ---------------------------------------------------------------------------
// String formatting
// ---------------------------------------------------------------------------

/// Format style for date strings.
#[derive(Debug, Clone, Copy)]
pub enum DateFmt {
    /// "Tue, 02 Jan 2018 23:04:46 GMT" (toUTCString)
    Utc = 0,
    /// "Wed Jan 03 2018 00:05:22 GMT+0100" (toString)
    Local = 1,
    /// "2018-01-02T23:02:56.927Z" (toISOString)
    Iso = 2,
    /// "1/2/2018, 11:40:40 PM" (toLocaleString)
    Locale = 3,
}

/// Which parts to include.
#[derive(Debug, Clone, Copy)]
pub enum DatePart {
    /// Date only
    Date = 1,
    /// Time only
    Time = 2,
    /// Both date and time
    Both = 3,
}

fn month_abbr(m: i32) -> &'static str {
    let start = (m * 3) as usize;
    std::str::from_utf8(&MONTH_NAMES[start..start + 3]).unwrap_or("???")
}

fn day_abbr(d: i32) -> &'static str {
    let start = (d * 3) as usize;
    std::str::from_utf8(&DAY_NAMES[start..start + 3]).unwrap_or("???")
}

/// Format a Date time value into a string.
///
/// Returns `None` for NaN (caller should produce "Invalid Date" for non-ISO
/// or a RangeError for ISO).
pub fn format_date(tv: f64, fmt: DateFmt, part: DatePart) -> Option<String> {
    let is_local = matches!(fmt, DateFmt::Local | DateFmt::Locale);
    let mut fields = [0.0; 9];
    if !get_date_fields(tv, &mut fields, is_local, false) {
        return None;
    }

    #[allow(clippy::cast_possible_truncation)]
    let y = fields[0] as i64;
    #[allow(clippy::cast_possible_truncation)]
    let mon = fields[1] as i32;
    #[allow(clippy::cast_possible_truncation)]
    let d = fields[2] as i32;
    #[allow(clippy::cast_possible_truncation)]
    let h = fields[3] as i32;
    #[allow(clippy::cast_possible_truncation)]
    let m = fields[4] as i32;
    #[allow(clippy::cast_possible_truncation)]
    let s = fields[5] as i32;
    #[allow(clippy::cast_possible_truncation)]
    let ms = fields[6] as i32;
    #[allow(clippy::cast_possible_truncation)]
    let wd = fields[7] as i32;
    #[allow(clippy::cast_possible_truncation)]
    let tz = fields[8] as i32;

    let mut buf = String::with_capacity(64);

    let part_val = part as u8;

    if part_val & 1 != 0 {
        match fmt {
            DateFmt::Utc => {
                let year_str = if y < 0 {
                    format!("-{:04}", -y)
                } else {
                    format!("{y:04}")
                };
                buf.push_str(&format!(
                    "{}, {:02} {} {} ",
                    day_abbr(wd),
                    d,
                    month_abbr(mon),
                    year_str,
                ));
            }
            DateFmt::Local => {
                let year_str = if y < 0 {
                    format!("-{:04}", -y)
                } else {
                    format!("{y:04}")
                };
                buf.push_str(&format!(
                    "{} {} {:02} {}",
                    day_abbr(wd),
                    month_abbr(mon),
                    d,
                    year_str,
                ));
                if part_val == 3 {
                    buf.push(' ');
                }
            }
            DateFmt::Iso => {
                if (0..=9999).contains(&y) {
                    buf.push_str(&format!("{y:04}"));
                } else {
                    buf.push_str(&format!("{y:+07}"));
                }
                buf.push_str(&format!("-{:02}-{:02}T", mon + 1, d));
            }
            DateFmt::Locale => {
                let year_str = if y < 0 {
                    format!("-{:04}", -y)
                } else {
                    format!("{y:04}")
                };
                buf.push_str(&format!("{:02}/{:02}/{}", mon + 1, d, year_str));
                if part_val == 3 {
                    buf.push_str(", ");
                }
            }
        }
    }

    if part_val & 2 != 0 {
        match fmt {
            DateFmt::Utc => {
                buf.push_str(&format!("{h:02}:{m:02}:{s:02} GMT"));
            }
            DateFmt::Local => {
                buf.push_str(&format!("{h:02}:{m:02}:{s:02} GMT"));
                if tz < 0 {
                    buf.push('-');
                    let abs_tz = -tz;
                    buf.push_str(&format!("{:02}{:02}", abs_tz / 60, abs_tz % 60));
                } else {
                    buf.push('+');
                    buf.push_str(&format!("{:02}{:02}", tz / 60, tz % 60));
                }
            }
            DateFmt::Iso => {
                buf.push_str(&format!("{h:02}:{m:02}:{s:02}.{ms:03}Z"));
            }
            DateFmt::Locale => {
                let ampm_h = (h + 11) % 12 + 1;
                let ampm = if h < 12 { 'A' } else { 'P' };
                buf.push_str(&format!("{ampm_h:02}:{m:02}:{s:02} {ampm}M"));
            }
        }
    }

    if buf.is_empty() {
        return None;
    }

    Some(buf)
}

// ---------------------------------------------------------------------------
// Date string parsing
// ---------------------------------------------------------------------------

/// Parser cursor over a byte slice.
struct DateParser<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> DateParser<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn peek(&self) -> u8 {
        if self.pos < self.data.len() {
            self.data[self.pos]
        } else {
            0
        }
    }

    fn skip_char(&mut self, c: u8) -> bool {
        if self.pos < self.data.len() && self.data[self.pos] == c {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn skip_spaces(&mut self) -> u8 {
        while self.pos < self.data.len() && self.data[self.pos] == b' ' {
            self.pos += 1;
        }
        self.peek()
    }

    fn skip_separators(&mut self) -> u8 {
        while self.pos < self.data.len() && matches!(self.data[self.pos], b'-' | b'/' | b'.' | b',')
        {
            self.pos += 1;
        }
        self.peek()
    }

    fn skip_until(&mut self, stoplist: &[u8]) -> u8 {
        while self.pos < self.data.len() && !stoplist.contains(&self.data[self.pos]) {
            self.pos += 1;
        }
        self.peek()
    }

    fn get_digits(&mut self, min_digits: usize, max_digits: usize) -> Option<i32> {
        let start = self.pos;
        let mut v: i32 = 0;
        while self.pos < self.data.len() {
            let c = self.data[self.pos];
            if !c.is_ascii_digit() {
                break;
            }
            if v >= 100_000_000 {
                return None;
            }
            v = v * 10 + i32::from(c - b'0');
            self.pos += 1;
            if max_digits > 0 && self.pos - start == max_digits {
                break;
            }
        }
        if self.pos - start < min_digits {
            return None;
        }
        Some(v)
    }

    fn get_milliseconds(&mut self) -> Option<i32> {
        let c = self.peek();
        if c == b'.' || c == b',' {
            self.pos += 1;
            let start = self.pos;
            let mut ms = 0;
            let mut mul = 100;
            while self.pos < self.data.len() {
                let ch = self.data[self.pos];
                if !ch.is_ascii_digit() {
                    break;
                }
                ms += i32::from(ch - b'0') * mul;
                mul /= 10;
                self.pos += 1;
                if self.pos - start == 9 {
                    break;
                }
            }
            if self.pos > start {
                return Some(ms);
            }
            // Revert separator if no digits
            self.pos -= 1;
        }
        Some(0)
    }

    fn get_tzoffset(&mut self, strict: bool) -> Option<i32> {
        if self.pos >= self.data.len() {
            return None;
        }
        let sgn = self.data[self.pos];
        self.pos += 1;
        if sgn == b'+' || sgn == b'-' {
            let n_start = self.pos;
            let hh_val = self.get_digits(1, 0)?;
            let n = self.pos - n_start;
            if strict && n != 2 && n != 4 {
                return None;
            }
            let (hh, mm) = if n > 2 {
                // 4+ digits: embedded HHMM
                let mut hh_tmp = hh_val;
                let mut digits = n;
                while digits > 4 {
                    digits -= 2;
                    hh_tmp /= 100;
                }
                (hh_tmp / 100, hh_tmp % 100)
            } else {
                let mm_val = if self.skip_char(b':') {
                    self.get_digits(2, 2)?
                } else {
                    0
                };
                (hh_val, mm_val)
            };
            if hh > 23 || mm > 59 {
                return None;
            }
            let tz = hh * 60 + mm;
            Some(if sgn == b'+' { tz } else { -tz })
        } else if sgn == b'Z' {
            Some(0)
        } else {
            None
        }
    }

    fn match_str_ci(&mut self, s: &[u8]) -> bool {
        let start = self.pos;
        for &expected in s {
            if self.pos >= self.data.len() {
                self.pos = start;
                return false;
            }
            if !self.data[self.pos].eq_ignore_ascii_case(&expected) {
                self.pos = start;
                return false;
            }
            self.pos += 1;
        }
        true
    }

    fn get_month_name(&mut self) -> Option<i32> {
        for n in 0..12 {
            let start = n * 3;
            let name = &MONTH_NAMES[start..start + 3];
            let saved = self.pos;
            if self.match_str_ci(name) {
                return Some(n as i32 + 1);
            }
            self.pos = saved;
        }
        None
    }

    fn get_tzabbr(&mut self) -> Option<i32> {
        static TZ_ABBRS: &[(&[u8], i32)] = &[
            (b"GMT", 0),
            (b"UTC", 0),
            (b"UT", 0),
            (b"Z", 0),
            (b"EDT", -4 * 60),
            (b"EST", -5 * 60),
            (b"CDT", -5 * 60),
            (b"CST", -6 * 60),
            (b"MDT", -6 * 60),
            (b"MST", -7 * 60),
            (b"PDT", -7 * 60),
            (b"PST", -8 * 60),
            (b"WET", 0),
            (b"WEST", 60),
            (b"CET", 60),
            (b"CEST", 2 * 60),
            (b"EET", 2 * 60),
            (b"EEST", 3 * 60),
        ];
        for &(name, offset) in TZ_ABBRS {
            let saved = self.pos;
            if self.match_str_ci(name) {
                return Some(offset);
            }
            self.pos = saved;
        }
        None
    }

    fn at_end(&self) -> bool {
        self.pos >= self.data.len() || self.data[self.pos] == 0
    }
}

/// Parse ISO 8601 date string. Returns `(fields, is_local)`.
///
/// fields: [year, month(0-based), day(1-based), hours, minutes, seconds, ms, 0, tz_offset_min]
fn parse_iso_string(data: &[u8]) -> Option<([i32; 9], bool)> {
    let mut p = DateParser::new(data);
    let mut fields = [0i32; 9];
    fields[2] = 1; // day defaults to 1
    let mut is_local = false;

    // Year
    let sgn = p.peek();
    if sgn == b'-' || sgn == b'+' {
        p.pos += 1;
        let year = p.get_digits(6, 6)?;
        if sgn == b'-' {
            if year == 0 {
                return None;
            }
            fields[0] = -year;
        } else {
            fields[0] = year;
        }
    } else {
        fields[0] = p.get_digits(4, 4)?;
    }

    if p.skip_char(b'-') {
        fields[1] = p.get_digits(2, 2)?; // month (1-based in ISO)
        if fields[1] < 1 {
            return None;
        }
        fields[1] -= 1; // convert to 0-based
        if p.skip_char(b'-') {
            fields[2] = p.get_digits(2, 2)?;
            if fields[2] < 1 {
                return None;
            }
        }
    }

    if p.skip_char(b'T') {
        is_local = true;
        let hour = p.get_digits(2, 2);
        let colon = hour.is_some() && p.skip_char(b':');
        let minute = if colon { p.get_digits(2, 2) } else { None };
        if let (Some(h), Some(m)) = (hour, minute) {
            fields[3] = h;
            fields[4] = m;
        } else {
            fields[3] = 100; // reject unconditionally
            return Some((fields, is_local));
        }
        if p.skip_char(b':') {
            let sec = p.get_digits(2, 2)?;
            fields[5] = sec;
            if let Some(ms) = p.get_milliseconds() {
                fields[6] = ms;
            }
        }
    }

    // Timezone
    if !p.at_end() {
        is_local = false;
        let tz = p.get_tzoffset(true)?;
        fields[8] = tz;
    }

    if !p.at_end() {
        return None;
    }

    Some((fields, is_local))
}

/// Parse non-ISO date strings (toString, toUTCString, and other common formats).
fn parse_other_string(data: &[u8]) -> Option<([i32; 9], bool)> {
    let mut p = DateParser::new(data);
    let mut fields = [0i32; 9];
    fields[0] = 2001;
    fields[1] = 1;
    fields[2] = 1;
    let mut is_local = true;

    let mut has_year = false;
    let mut has_mon = false;
    let mut has_time = false;
    let mut num = [0i32; 3];
    let mut num_index = 0usize;

    while p.skip_spaces() != 0 && !p.at_end() {
        let p_start = p.pos;
        let c = p.peek();

        if c == b'+' || c == b'-' {
            if has_time {
                let saved = p.pos;
                if let Some(tz) = p.get_tzoffset(false) {
                    fields[8] = tz;
                    is_local = false;
                } else {
                    p.pos = saved + 1; // skip sign
                    if let Some(val) = p.get_digits(1, 0) {
                        let val = if c == b'-' {
                            if val == 0 {
                                return None;
                            }
                            -val
                        } else {
                            val
                        };
                        fields[0] = val;
                        has_year = true;
                    }
                }
            } else {
                p.pos += 1;
                if let Some(val) = p.get_digits(1, 0) {
                    let val = if c == b'-' {
                        if val == 0 {
                            return None;
                        }
                        -val
                    } else {
                        val
                    };
                    fields[0] = val;
                    has_year = true;
                }
            }
        } else if let Some(val) = p.get_digits(1, 0) {
            if p.skip_char(b':') {
                // Time part
                fields[3] = val;
                fields[4] = p.get_digits(1, 2)?;
                if p.skip_char(b':') {
                    fields[5] = p.get_digits(1, 2)?;
                    if let Some(ms) = p.get_milliseconds() {
                        fields[6] = ms;
                    }
                } else if !p.at_end() && p.peek() != b' ' {
                    return None;
                }
                has_time = true;
            } else {
                let digit_len = p.pos - p_start;
                if digit_len > 2 {
                    fields[0] = val;
                    has_year = true;
                } else if !(1..=31).contains(&val) {
                    fields[0] = val + i32::from(val < 100) * 1900 + i32::from(val < 50) * 100;
                    has_year = true;
                } else {
                    if num_index >= 3 {
                        return None;
                    }
                    num[num_index] = val;
                    num_index += 1;
                }
            }
        } else if let Some(month_val) = p.get_month_name() {
            fields[1] = month_val;
            has_mon = true;
            p.skip_until(b"0123456789 -/(");
        } else if has_time && p.match_str_ci(b"PM") {
            if fields[3] != 12 {
                fields[3] += 12;
            }
            continue;
        } else if has_time && p.match_str_ci(b"AM") {
            if fields[3] > 12 {
                return None;
            }
            if fields[3] == 12 {
                fields[3] -= 12;
            }
            continue;
        } else if let Some(tz_offset) = p.get_tzabbr() {
            fields[8] = tz_offset;
            is_local = false;
            continue;
        } else if c == b'(' {
            let mut level = 0i32;
            while !p.at_end() {
                let ch = p.data[p.pos];
                p.pos += 1;
                if ch == b'(' {
                    level += 1;
                }
                if ch == b')' {
                    level -= 1;
                    if level == 0 {
                        break;
                    }
                }
            }
            if level > 0 {
                return None;
            }
        } else if c == b')' {
            return None;
        } else {
            if u8::from(has_year) + u8::from(has_mon) + u8::from(has_time) + num_index as u8 > 0 {
                return None;
            }
            p.skip_until(b" -/(");
        }
        p.skip_separators();
    }

    if num_index as u8 + u8::from(has_year) + u8::from(has_mon) > 3 {
        return None;
    }

    match num_index {
        0 => {
            if !has_year {
                return None;
            }
        }
        1 => {
            if has_mon {
                fields[2] = num[0];
            } else {
                fields[1] = num[0];
            }
        }
        2 => {
            if has_year {
                fields[1] = num[0];
                fields[2] = num[1];
            } else if has_mon {
                fields[0] = num[1] + i32::from(num[1] < 100) * 1900 + i32::from(num[1] < 50) * 100;
                fields[2] = num[0];
            } else {
                fields[1] = num[0];
                fields[2] = num[1];
            }
        }
        3 => {
            fields[0] = num[2] + i32::from(num[2] < 100) * 1900 + i32::from(num[2] < 50) * 100;
            fields[1] = num[0];
            fields[2] = num[1];
        }
        _ => return None,
    }

    if fields[1] < 1 || fields[2] < 1 {
        return None;
    }
    fields[1] -= 1; // convert month to 0-based
    Some((fields, is_local))
}

/// Parse a date string per `Date.parse()`. Returns the time value in ms, or NaN.
pub fn parse_date_string(input: &str) -> f64 {
    // Convert to byte buffer, replacing Unicode minus sign with ASCII minus
    let mut buf = Vec::with_capacity(input.len().min(128));
    for ch in input.chars().take(127) {
        if ch == '\u{2212}' {
            buf.push(b'-');
        } else if (ch as u32) > 255 {
            buf.push(b'x');
        } else {
            buf.push(ch as u8);
        }
    }
    buf.push(0); // null-terminate

    let try_iso = parse_iso_string(&buf);
    let (fields, is_local) = if let Some(result) = try_iso {
        result
    } else if let Some(result) = parse_other_string(&buf) {
        result
    } else {
        return f64::NAN;
    };

    // Validate fields
    static FIELD_MAX: [i32; 6] = [0, 11, 31, 24, 59, 59];
    for i in 1..6 {
        if fields[i] > FIELD_MAX[i] {
            return f64::NAN;
        }
    }
    // Special case: 24:00:00.000 is allowed but not 24:00:00.001
    if fields[3] == 24 && (fields[4] != 0 || fields[5] != 0 || fields[6] != 0) {
        return f64::NAN;
    }

    let fields_f64: [f64; 7] = [
        f64::from(fields[0]),
        f64::from(fields[1]),
        f64::from(fields[2]),
        f64::from(fields[3]),
        f64::from(fields[4]),
        f64::from(fields[5]),
        f64::from(fields[6]),
    ];

    set_date_fields(&fields_f64, is_local) - f64::from(fields[8]) * MS_PER_MINUTE as f64
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_time_clip_valid_values() {
        assert_eq!(time_clip(0.0), 0.0);
        assert_eq!(time_clip(1_000_000.0), 1_000_000.0);
        assert!(time_clip(1e16).is_nan());
        assert!(time_clip(-1e16).is_nan());
        assert!(time_clip(f64::NAN).is_nan());
        assert!(time_clip(f64::INFINITY).is_nan());
    }

    #[test]
    fn test_should_compute_days_from_year() {
        assert_eq!(days_from_year(1970), 0);
        assert_eq!(days_from_year(1971), 365);
    }

    #[test]
    fn test_should_decompose_epoch() {
        let mut fields = [0.0; 9];
        assert!(get_date_fields(0.0, &mut fields, false, false));
        assert_eq!(fields[0], 1970.0); // year
        assert_eq!(fields[1], 0.0); // month (Jan)
        assert_eq!(fields[2], 1.0); // day
        assert_eq!(fields[3], 0.0); // hours
        assert_eq!(fields[7], 4.0); // Thursday
    }

    #[test]
    fn test_should_return_nan_for_invalid_date() {
        let mut fields = [0.0; 9];
        assert!(!get_date_fields(f64::NAN, &mut fields, false, false));
    }

    #[test]
    fn test_should_roundtrip_fields() {
        // 2024-06-15T12:30:45.123Z
        let original = 1_718_451_045_123.0;
        let mut fields = [0.0; 9];
        assert!(get_date_fields(original, &mut fields, false, false));
        let repacked: [f64; 7] = [
            fields[0], fields[1], fields[2], fields[3], fields[4], fields[5], fields[6],
        ];
        let result = set_date_fields(&repacked, false);
        assert!((result - original).abs() < 1.0);
    }

    #[test]
    fn test_should_parse_iso_date() {
        let tv = parse_date_string("2024-01-15T00:00:00.000Z");
        assert!(!tv.is_nan());
        let mut fields = [0.0; 9];
        assert!(get_date_fields(tv, &mut fields, false, false));
        assert_eq!(fields[0], 2024.0);
        assert_eq!(fields[1], 0.0); // January
        assert_eq!(fields[2], 15.0);
    }

    #[test]
    fn test_should_parse_iso_date_only() {
        let tv = parse_date_string("2024-01-15");
        assert!(!tv.is_nan());
    }

    #[test]
    fn test_should_format_iso() {
        let tv = 0.0; // 1970-01-01T00:00:00.000Z
        let s = format_date(tv, DateFmt::Iso, DatePart::Both);
        assert_eq!(s, Some("1970-01-01T00:00:00.000Z".to_owned()));
    }

    #[test]
    fn test_should_format_utc() {
        let tv = 0.0;
        let s = format_date(tv, DateFmt::Utc, DatePart::Both);
        assert_eq!(s, Some("Thu, 01 Jan 1970 00:00:00 GMT".to_owned()));
    }

    #[test]
    fn test_should_return_nan_for_invalid_string() {
        assert!(parse_date_string("not a date").is_nan());
    }

    #[test]
    fn test_should_construct_utc() {
        let tv = construct_utc(&[2024.0, 0.0, 1.0]);
        assert!(!tv.is_nan());
        let mut fields = [0.0; 9];
        assert!(get_date_fields(tv, &mut fields, false, false));
        assert_eq!(fields[0], 2024.0);
        assert_eq!(fields[1], 0.0);
        assert_eq!(fields[2], 1.0);
    }

    #[test]
    fn test_should_date_now_be_reasonable() {
        let now = date_now();
        // Should be after 2020-01-01
        assert!(now > 1_577_836_800_000.0);
    }
}
