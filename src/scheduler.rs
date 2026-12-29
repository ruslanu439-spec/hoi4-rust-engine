//! Documented event delays and an explicit chronological queue. No game tick,
//! event effects, MTTH, random generator, or inferred HOI4 civil calendar.
use crate::{
    events::{Catalog, DelayMetadata, EventCall, documented_delay},
    script::{Entry, Value},
};
use std::collections::{BTreeMap, BTreeSet};

const HOURS_PER_DAY: u64 = 24;

/// A whole hour on the caller's timeline. An epoch is necessary to attach date labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct GameHour(pub u64);

impl GameHour {
    pub fn checked_add(self, hours: u64) -> Result<Self, TimingError> {
        self.0
            .checked_add(hours)
            .map(Self)
            .ok_or(TimingError::HourOverflow)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingError {
    HourOverflow,
    RandomDrawsRequired,
    RandomDrawOutOfBounds,
    UnresolvedDelay,
    InvalidClockLabel,
    CalendarDateUnavailable,
    SequenceExhausted,
}

/// Bounds are in whole hours. Each random upper bound is exclusive unless zero,
/// in which case that field contributes zero. They don't imply a distribution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DelaySpec {
    Documented {
        base_hours: u64,
        random_hours_exclusive: u64,
        random_days_hours_exclusive: u64,
    },
    Unresolved {
        reasons: Vec<String>,
    },
}

/// Explicit external draws; the scheduler doesn't generate or seed RNG.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RandomDraws {
    pub hours_component: u64,
    pub days_component_in_hours: u64,
}

impl DelaySpec {
    /// Resolve a source reference against the unexecuted event-call AST.
    pub fn from_call(catalog: &Catalog, call: &EventCall) -> Self {
        let Some(Entry::Assign {
            key,
            op,
            value: Value::Block(body),
        }) = catalog.entry(&call.source)
        else {
            return Self::Unresolved {
                reasons: vec!["event invocation has no indexed plain block".into()],
            };
        };
        // A SourceRef is only a file number and an entry path. After reindexing,
        // the same path may point to a different invocation.
        let delay = documented_delay(body);
        let mut ids = body
            .iter()
            .filter(|e| matches!(e, Entry::Assign { key, .. } if key == "id"));
        let target = match ids.next() {
            Some(Entry::Assign {
                op,
                value: Value::Atom(id),
                ..
            }) if op == "=" && !id.is_empty() && ids.next().is_none() => Some(id.as_str()),
            _ => None,
        };
        if key != call.kind.as_key()
            || op != "="
            || target != call.target.as_deref()
            || delay != call.delay
        {
            return Self::Unresolved {
                reasons: vec!["indexed invocation no longer matches the event call".into()],
            };
        }
        Self::from_metadata(body, delay)
    }

    /// The installed effect documentation defines hours + days*24 + months*720.
    /// Weekly timing parameters aren't documented there, so they don't silently
    /// turn into zero or a guessed conversion. A week expressed as days=7 is valid.
    pub fn from_entries(body: &[Entry]) -> Self {
        Self::from_metadata(body, documented_delay(body))
    }

    fn from_metadata(body: &[Entry], delay: DelayMetadata) -> Self {
        let mut reasons = delay.uncertainties;
        for entry in body {
            // The structural parser also accepts lists. A bare timing key in
            // such a list must not silently become an immediate invocation.
            if let Entry::Bare(Value::Atom(key) | Value::Tagged(key, _)) = entry
                && matches!(
                    key.as_str(),
                    "hours"
                        | "days"
                        | "months"
                        | "random_hours"
                        | "random_days"
                        | "random"
                        | "weeks"
                        | "random_weeks"
                        | "random_months"
                )
            {
                reasons.push(format!("missing assignment for event timing field: {key}"));
            }
            if let Entry::Assign { key, .. } = entry
                && matches!(key.as_str(), "weeks" | "random_weeks" | "random_months")
            {
                reasons.push(format!("undocumented event timing field: {key}"));
            }
        }
        match (
            delay.base_hours,
            delay.random_hours_exclusive,
            delay.random_days_hours_exclusive,
        ) {
            (Some(base_hours), Some(random_hours_exclusive), Some(random_days_hours_exclusive))
                if reasons.is_empty() =>
            {
                Self::Documented {
                    base_hours,
                    random_hours_exclusive,
                    random_days_hours_exclusive,
                }
            }
            _ => Self::Unresolved { reasons },
        }
    }

    fn components(&self) -> Result<(u64, u64, u64), TimingError> {
        match self {
            Self::Documented {
                base_hours,
                random_hours_exclusive,
                random_days_hours_exclusive,
            } => Ok((
                *base_hours,
                *random_hours_exclusive,
                *random_days_hours_exclusive,
            )),
            Self::Unresolved { .. } => Err(TimingError::UnresolvedDelay),
        }
    }

    /// Inclusive arithmetic lower and upper bounds, not a histogram.
    pub fn bounds(&self) -> Result<(u64, u64), TimingError> {
        let (base, h, d) = self.components()?;
        let end = GameHour(base)
            .checked_add(h.saturating_sub(1))?
            .checked_add(d.saturating_sub(1))?;
        Ok((base, end.0))
    }

    pub fn resolve(&self, draws: Option<RandomDraws>) -> Result<u64, TimingError> {
        let (base, h, d) = self.components()?;
        let draws = match draws {
            Some(draws) => draws,
            None if h <= 1 && d <= 1 => RandomDraws::default(),
            None => return Err(TimingError::RandomDrawsRequired),
        };
        if draws.hours_component > h.saturating_sub(1)
            || draws.days_component_in_hours > d.saturating_sub(1)
        {
            return Err(TimingError::RandomDrawOutOfBounds);
        }
        Ok(GameHour(base)
            .checked_add(draws.hours_component)?
            .checked_add(draws.days_component_in_hours)?
            .0)
    }
}

/// A civil label, independent of the mapping to elapsed days. The calendar
/// provider, not the label, decides which dates exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateLabel {
    pub year: u32,
    pub month: u8,
    pub day: u8,
}

impl DateLabel {
    pub const fn new(year: u32, month: u8, day: u8) -> Self {
        Self { year, month, day }
    }

    fn valid_components(self) -> bool {
        (1..=12).contains(&self.month) && (1..=31).contains(&self.day)
    }
}

/// Bijection, in chronological order, between available date labels and whole
/// days since an explicitly chosen epoch. None signals unsupported/unknown.
/// Vanilla HOI4 month lengths and leap-day handling are deliberately unspecified.
pub trait CalendarRules {
    fn ordinal(&self, date: DateLabel) -> Option<u64>;
    fn date(&self, ordinal: u64) -> Option<DateLabel>;
}

/// Explicit civil-calendar choice. Neither policy is asserted to be the
/// original game's internal calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeapPolicy {
    /// Proleptic Gregorian century and 400-year rules.
    Gregorian,
    /// Every year has 365 days; February always has 28 days.
    NoLeap,
}

impl LeapPolicy {
    fn month_length(self, year: u32, month: u8) -> Option<u8> {
        if year == 0 {
            return None;
        }
        Some(match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if self == Self::Gregorian
                && year % 4 == 0
                && (year % 100 != 0 || year % 400 == 0) =>
            {
                29
            }
            2 => 28,
            _ => return None,
        })
    }

    /// Absolute days before January 1 of a positive year. Internal u64
    /// argument also permits the exclusive boundary u32::MAX + 1.
    fn year_start(self, year: u64) -> Option<u64> {
        let preceding = year.checked_sub(1)?;
        let ordinary = preceding.checked_mul(365)?;
        let leaps = match self {
            Self::NoLeap => 0,
            Self::Gregorian => preceding / 4 - preceding / 100 + preceding / 400,
        };
        ordinary.checked_add(leaps)
    }

    fn absolute_day(self, date: DateLabel) -> Option<u64> {
        let length = self.month_length(date.year, date.month)?;
        if date.day == 0 || date.day > length {
            return None;
        }
        let mut result = self.year_start(u64::from(date.year))?;
        for month in 1..date.month {
            result = result.checked_add(u64::from(self.month_length(date.year, month)?))?;
        }
        result.checked_add(u64::from(date.day - 1))
    }
}

/// Deterministic civil calendar with caller-selected day-zero epoch. Date
/// labels are limited to years 1..=u32::MAX and valid month days for the chosen
/// policy. Dates before the epoch or beyond that domain are unavailable.
/// This requires no date table, original executable, or assumed game epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CivilCalendar {
    epoch: DateLabel,
    epoch_day: u64,
    leap_policy: LeapPolicy,
}

impl CivilCalendar {
    pub fn new(epoch: DateLabel, leap_policy: LeapPolicy) -> Result<Self, TimingError> {
        let epoch_day = leap_policy
            .absolute_day(epoch)
            .ok_or(TimingError::InvalidClockLabel)?;
        Ok(Self {
            epoch,
            epoch_day,
            leap_policy,
        })
    }
    pub fn epoch(&self) -> DateLabel {
        self.epoch
    }
    pub fn leap_policy(&self) -> LeapPolicy {
        self.leap_policy
    }
}

impl CalendarRules for CivilCalendar {
    fn ordinal(&self, date: DateLabel) -> Option<u64> {
        self.leap_policy
            .absolute_day(date)?
            .checked_sub(self.epoch_day)
    }
    fn date(&self, ordinal: u64) -> Option<DateLabel> {
        let absolute = self.epoch_day.checked_add(ordinal)?;
        let mut low = 1u64;
        let mut high = u64::from(u32::MAX) + 1;
        if absolute >= self.leap_policy.year_start(high)? {
            return None;
        }
        // At most 32 year-boundary checks even for the maximum year.
        while low + 1 < high {
            let mid = low + (high - low) / 2;
            if self.leap_policy.year_start(mid)? <= absolute {
                low = mid;
            } else {
                high = mid;
            }
        }
        let year = u32::try_from(low).ok()?;
        let mut remaining = absolute.checked_sub(self.leap_policy.year_start(low)?)?;
        for month in 1..=12 {
            let length = u64::from(self.leap_policy.month_length(year, month)?);
            if remaining < length {
                return Some(DateLabel::new(
                    year,
                    month,
                    u8::try_from(remaining + 1).ok()?,
                ));
            }
            remaining -= length;
        }
        None
    }
}

/// A date label and a zero-based hour since its midnight, not a parser for
/// arbitrary savegame datetime syntax.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockLabel {
    pub date: DateLabel,
    pub hour: u8,
}

impl ClockLabel {
    pub const fn new(date: DateLabel, hour: u8) -> Self {
        Self { date, hour }
    }

    pub fn to_hour(self, rules: &(impl CalendarRules + ?Sized)) -> Result<GameHour, TimingError> {
        if u64::from(self.hour) >= HOURS_PER_DAY || !self.date.valid_components() {
            return Err(TimingError::InvalidClockLabel);
        }
        let day = rules
            .ordinal(self.date)
            .ok_or(TimingError::CalendarDateUnavailable)?;
        let midnight = day
            .checked_mul(HOURS_PER_DAY)
            .ok_or(TimingError::HourOverflow)?;
        GameHour(midnight).checked_add(u64::from(self.hour))
    }

    pub fn from_hour(
        hour: GameHour,
        rules: &(impl CalendarRules + ?Sized),
    ) -> Result<Self, TimingError> {
        let date = rules
            .date(hour.0 / HOURS_PER_DAY)
            .ok_or(TimingError::CalendarDateUnavailable)?;
        if !date.valid_components() {
            return Err(TimingError::InvalidClockLabel);
        }
        Ok(Self::new(date, (hour.0 % HOURS_PER_DAY) as u8))
    }
}

/// Failure to construct a finite, caller-labelled calendar month series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalendarMonthSeriesError {
    Empty,
    /// Days 29..31 may not exist in each selected month. We deliberately
    /// reject rather than clamp, skip or infer an engine-specific policy.
    UnsupportedAnchorDay(u8),
    Timing(TimingError),
}

/// One occurrence per successive civil month under the caller's explicit
/// calendar, preserving the first label's day (1..=28) and hour (0..=23).
/// The entire finite series is validated by its endpoints; no date vector,
/// original-game calendar inference, or entity/hook dispatch is performed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalendarMonthSeries {
    calendar: CivilCalendar,
    first: ClockLabel,
    count: u64,
    first_due: GameHour,
    last_due: GameHour,
}

fn civil_month_index(date: DateLabel) -> Option<u64> {
    if !(1..=12).contains(&date.month) {
        return None;
    }
    u64::from(date.year.checked_sub(1)?)
        .checked_mul(12)?
        .checked_add(u64::from(date.month - 1))
}

fn month_series_label(first: ClockLabel, index: u64) -> Option<ClockLabel> {
    let month = civil_month_index(first.date)?.checked_add(index)?;
    let year = u32::try_from((month / 12).checked_add(1)?).ok()?;
    Some(ClockLabel::new(
        DateLabel::new(year, (month % 12 + 1) as u8, first.date.day),
        first.hour,
    ))
}

impl CalendarMonthSeries {
    /// Explicit finite count, rather than an assumed monthly interval or
    /// automatically discovered game dispatch. Because every month contains
    /// days 1..=28, checked valid endpoints in a supported civil calendar
    /// prove that every intermediate label exists in increasing order.
    pub fn new(
        calendar: CivilCalendar,
        first: ClockLabel,
        count: u64,
    ) -> Result<Self, CalendarMonthSeriesError> {
        use CalendarMonthSeriesError::*;
        if count == 0 {
            return Err(Empty);
        }
        if !(1..=28).contains(&first.date.day) {
            return Err(UnsupportedAnchorDay(first.date.day));
        }
        let first_due = first.to_hour(&calendar).map_err(Timing)?;
        let last = month_series_label(first, count - 1)
            .ok_or(Timing(TimingError::CalendarDateUnavailable))?;
        let last_due = last.to_hour(&calendar).map_err(Timing)?;
        Ok(Self {
            calendar,
            first,
            count,
            first_due,
            last_due,
        })
    }
    pub const fn calendar(&self) -> CivilCalendar {
        self.calendar
    }
    pub const fn first_label(&self) -> ClockLabel {
        self.first
    }
    pub const fn count(&self) -> u64 {
        self.count
    }
    pub const fn first_due(&self) -> GameHour {
        self.first_due
    }
    pub const fn last_due(&self) -> GameHour {
        self.last_due
    }

    /// Random access without materializing preceding occurrences.
    pub fn due_at(&self, index: u64) -> Option<GameHour> {
        if index >= self.count {
            return None;
        }
        month_series_label(self.first, index)?
            .to_hour(&self.calendar)
            .ok()
    }

    /// Exact series membership, not proximity or a rounded calendar day.
    pub fn index_of(&self, due: GameHour) -> Option<u64> {
        if due < self.first_due || due > self.last_due {
            return None;
        }
        let label = ClockLabel::from_hour(due, &self.calendar).ok()?;
        if label.date.day != self.first.date.day || label.hour != self.first.hour {
            return None;
        }
        let index =
            civil_month_index(label.date)?.checked_sub(civil_month_index(self.first.date)?)?;
        (index < self.count).then_some(index)
    }
    pub fn contains(&self, due: GameHour) -> bool {
        self.index_of(due).is_some()
    }

    /// Only a verified member has a successor. A nonmember cannot be used to
    /// silently advance a caller's recurrence cursor.
    pub fn next_after(&self, due: GameHour) -> Option<GameHour> {
        self.due_at(self.index_of(due)?.checked_add(1)?)
    }

    /// Number of occurrences at or before the inclusive horizon, including
    /// arbitrary nonmember hours. Constant-space, independent of series size.
    pub fn count_through(&self, through: GameHour) -> u64 {
        if through < self.first_due {
            return 0;
        }
        if through >= self.last_due {
            return self.count;
        }
        // The horizon is strictly within the verified civil date interval;
        // the bounded label and month offset must exist.
        let label = ClockLabel::from_hour(through, &self.calendar)
            .expect("within validated calendar endpoints");
        let index = civil_month_index(label.date).expect("valid calendar label")
            - civil_month_index(self.first.date).expect("validated anchor");
        let at = self.due_at(index).expect("within validated month series");
        index + u64::from(at <= through)
    }
}
/// Original engine event tie order is not assumed. This queue's contract is
/// ascending explicit time, then FIFO based on successful insertion order.
#[derive(Debug)]
pub struct EventQueue<T> {
    entries: BTreeMap<(GameHour, u64), T>,
    sequence: u64,
}

impl<T> Default for EventQueue<T> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedEvent<T> {
    pub due: GameHour,
    pub sequence: u64,
    pub payload: T,
}

/// In-memory queue records, not an encoding of the original game's saves.
/// `next_sequence` retains consumed identifiers even when all events were popped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueCheckpoint<T> {
    pub next_sequence: u64,
    pub events: Vec<QueuedEvent<T>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckpointError {
    DuplicateSequence { sequence: u64 },
    SequenceOutOfBounds { sequence: u64, next_sequence: u64 },
}

impl<T> EventQueue<T> {
    /// Snapshot without consuming the queue; payload cloning is explicit.
    /// Events are in the same chronological/FIFO order used by `pop_due`.
    pub fn checkpoint(&self) -> QueueCheckpoint<T>
    where
        T: Clone,
    {
        QueueCheckpoint {
            next_sequence: self.sequence,
            events: self
                .entries
                .iter()
                .map(|(&(due, sequence), payload)| QueuedEvent {
                    due,
                    sequence,
                    payload: payload.clone(),
                })
                .collect(),
        }
    }

    /// Move all pending payloads into a checkpoint without requiring `Clone`.
    pub fn into_checkpoint(self) -> QueueCheckpoint<T> {
        QueueCheckpoint {
            next_sequence: self.sequence,
            events: self
                .entries
                .into_iter()
                .map(|((due, sequence), payload)| QueuedEvent {
                    due,
                    sequence,
                    payload,
                })
                .collect(),
        }
    }

    /// Validate untrusted records and create a queue independently of record
    /// order. Sequence numbers must be globally unique and strictly below
    /// next_sequence; gaps are allowed because prior events may have been popped.
    /// u64::MAX is a valid exhausted next_sequence, never an event identifier.
    pub fn from_checkpoint(checkpoint: QueueCheckpoint<T>) -> Result<Self, CheckpointError> {
        let QueueCheckpoint {
            next_sequence,
            events,
        } = checkpoint;
        let mut used = BTreeSet::new();
        let mut entries = BTreeMap::new();
        for QueuedEvent {
            due,
            sequence,
            payload,
        } in events
        {
            if sequence >= next_sequence {
                return Err(CheckpointError::SequenceOutOfBounds {
                    sequence,
                    next_sequence,
                });
            }
            if !used.insert(sequence) {
                return Err(CheckpointError::DuplicateSequence { sequence });
            }
            entries.insert((due, sequence), payload);
        }
        Ok(Self {
            entries,
            sequence: next_sequence,
        })
    }
    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            sequence: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the sequence number, monotonic across successful insertions.
    pub fn enqueue_at(&mut self, time: GameHour, payload: T) -> Result<u64, TimingError> {
        let seq = self.sequence;
        self.sequence = seq.checked_add(1).ok_or(TimingError::SequenceExhausted)?;
        self.entries.insert((time, seq), payload);
        Ok(seq)
    }

    /// Errors never enqueue an event or consume a sequence number.
    pub fn enqueue_after(
        &mut self,
        now: GameHour,
        delay: &DelaySpec,
        draws: Option<RandomDraws>,
        payload: T,
    ) -> Result<u64, TimingError> {
        self.enqueue_at(now.checked_add(delay.resolve(draws)?)?, payload)
    }

    pub fn next_due_at(&self) -> Option<GameHour> {
        self.entries.first_key_value().map(|(&(time, _), _)| time)
    }

    pub fn pop_due(&mut self, now: GameHour) -> Option<QueuedEvent<T>> {
        if self.next_due_at()? > now {
            return None;
        }
        let ((due, sequence), payload) = self.entries.pop_first()?;
        Some(QueuedEvent {
            due,
            sequence,
            payload,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{events::FileKind, script};

    #[test]
    fn malformed_timing_does_not_queue_or_consume_a_sequence() {
        let mut queue = EventQueue::new();
        for input in ["days 2", "hours", "hours=3 random_days 5", "weeks 1"] {
            let delay = DelaySpec::from_entries(&script::parse(input).unwrap());
            assert_eq!(
                queue.enqueue_after(GameHour(0), &delay, None, ()),
                Err(TimingError::UnresolvedDelay),
                "{input}"
            );
        }
        assert!(queue.is_empty());
        assert_eq!(queue.enqueue_at(GameHour(0), ()), Ok(0));
    }

    #[test]
    fn stale_source_paths_cannot_supply_another_calls_delay() {
        fn catalog(invocation: &str) -> Catalog {
            let mut catalog = Catalog::default();
            let source = format!("country_event={{ id=test.1 immediate={{ {invocation} }} }}");
            assert!(catalog.add_text("sample.txt".into(), FileKind::Events, &source));
            catalog.finish();
            catalog
        }
        let original = catalog("country_event={ id=test.2 hours=6 }");
        let call = &original.event_calls[0];
        assert_eq!(DelaySpec::from_call(&original, call).resolve(None), Ok(6));
        for changed in [
            "country_event={ id=test.2 hours=12 }",
            "country_event={ id=test.3 hours=6 }",
            "news_event={ id=test.2 hours=6 }",
            "other={ id=test.2 hours=6 }",
        ] {
            assert_eq!(
                DelaySpec::from_call(&catalog(changed), call).resolve(None),
                Err(TimingError::UnresolvedDelay),
                "{changed}"
            );
        }
    }
}
