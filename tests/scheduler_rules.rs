#![allow(dead_code)]
use hoi4_data_engine::{events, scheduler, script};
use scheduler::*;

fn delay(source: &str) -> DelaySpec {
    DelaySpec::from_entries(&script::parse(source).unwrap())
}

#[test]
fn documented_fields_are_additive_and_random_draws_are_explicit() {
    let d = delay("hours=12 days=5 months=1 random_hours=18 random_days=2 random={chance=50}");
    assert_eq!(d.bounds(), Ok((852, 916)));
    assert_eq!(d.resolve(None), Err(TimingError::RandomDrawsRequired));
    assert_eq!(
        d.resolve(Some(RandomDraws {
            hours_component: 17,
            days_component_in_hours: 47
        })),
        Ok(916)
    );
    assert_eq!(
        d.resolve(Some(RandomDraws {
            hours_component: 18,
            days_component_in_hours: 0
        })),
        Err(TimingError::RandomDrawOutOfBounds)
    );
    assert_eq!(
        d.resolve(Some(RandomDraws {
            hours_component: 0,
            days_component_in_hours: 48
        })),
        Err(TimingError::RandomDrawOutOfBounds)
    );
    assert_eq!(delay("hours=1 random=6").bounds(), Ok((1, 6)));
    assert_eq!(delay("random={ chance=40 weeks=7 }").resolve(None), Ok(0));
    assert_eq!(delay("random_hours=1").resolve(None), Ok(0));
    assert_eq!(delay("days=7").resolve(None), Ok(168));
}

#[test]
fn uncertain_and_overflowing_delays_never_get_an_implicit_time() {
    for s in [
        "days=var:x",
        "days=1 days=2",
        "weeks=1",
        "random_weeks=1",
        "random_months=1",
        "random=6 random_hours=18",
        "days=18446744073709551615",
    ] {
        let d = delay(s);
        assert!(matches!(d, DelaySpec::Unresolved { .. }), "{s}: {d:?}");
        assert_eq!(d.resolve(None), Err(TimingError::UnresolvedDelay));
    }
    let valid_base = delay("hours=18446744073709551615 random_hours=2");
    assert_eq!(valid_base.bounds(), Err(TimingError::HourOverflow));
    assert_eq!(
        GameHour(u64::MAX).checked_add(1),
        Err(TimingError::HourOverflow)
    );
    let mut q = EventQueue::new();
    assert_eq!(
        q.enqueue_after(GameHour(1), &delay("weeks=1"), None, ()),
        Err(TimingError::UnresolvedDelay)
    );
    assert!(q.is_empty());
}

#[test]
fn queue_uses_explicit_hours_then_insertion_order() {
    let mut queue = EventQueue::new();
    let first = queue.enqueue_at(GameHour(10), "first tie").unwrap();
    queue.enqueue_at(GameHour(7), "earliest").unwrap();
    let second = queue
        .enqueue_after(GameHour(4), &delay("hours=6"), None, "second tie")
        .unwrap();
    assert!(first < second);
    assert_eq!(queue.len(), 3);
    assert_eq!(queue.next_due_at(), Some(GameHour(7)));
    assert!(queue.pop_due(GameHour(6)).is_none());
    assert_eq!(queue.pop_due(GameHour(7)).unwrap().payload, "earliest");
    assert_eq!(queue.pop_due(GameHour(15)).unwrap().payload, "first tie");
    assert_eq!(queue.pop_due(GameHour(15)).unwrap().payload, "second tie");
    assert!(queue.pop_due(GameHour(15)).is_none());
}

#[test]
fn day_month_and_year_rollover_follow_only_explicit_calendar_rules() {
    struct FixtureCalendar(&'static [DateLabel]);
    impl CalendarRules for FixtureCalendar {
        fn ordinal(&self, date: DateLabel) -> Option<u64> {
            self.0.iter().position(|&x| x == date).map(|day| day as u64)
        }
        fn date(&self, ordinal: u64) -> Option<DateLabel> {
            self.0.get(usize::try_from(ordinal).ok()?).copied()
        }
    }
    static JAN: [DateLabel; 2] = [DateLabel::new(1936, 1, 31), DateLabel::new(1936, 2, 1)];
    static FEB_365: [DateLabel; 2] = [DateLabel::new(1936, 2, 28), DateLabel::new(1936, 3, 1)];
    static FEB_LEAP: [DateLabel; 3] = [
        DateLabel::new(1936, 2, 28),
        DateLabel::new(1936, 2, 29),
        DateLabel::new(1936, 3, 1),
    ];
    static DEC: [DateLabel; 2] = [DateLabel::new(1936, 12, 31), DateLabel::new(1937, 1, 1)];
    for dates in [&JAN[..], &FEB_365, &FEB_LEAP, &DEC] {
        let layout = FixtureCalendar(dates);
        let at = ClockLabel::new(dates[0], 23).to_hour(&layout).unwrap();
        assert_eq!(at, GameHour(23));
        assert_eq!(
            ClockLabel::from_hour(at.checked_add(1).unwrap(), &layout),
            Ok(ClockLabel::new(dates[1], 0))
        );
        assert_eq!(
            ClockLabel::new(dates[0], 24).to_hour(&layout),
            Err(TimingError::InvalidClockLabel)
        );
        assert_eq!(
            ClockLabel::from_hour(GameHour(72), &layout),
            Err(TimingError::CalendarDateUnavailable)
        );
    }
}

#[test]
#[ignore = "requires original HOI4 installation; set HOI4_DIR"]
fn installed_hoi4_original_examples() {
    use events::{Catalog, FileKind};
    use std::{fs, path::PathBuf};
    let root = std::env::var_os("HOI4_DIR").expect("set HOI4_DIR to the installed game directory");
    let path = PathBuf::from(root).join("events/AAT_Sweden.txt");
    let text = fs::read_to_string(&path).unwrap();
    let mut cat = Catalog::default();
    assert!(cat.add_text(path, FileKind::Events, &text));
    cat.finish();
    for (id, expected) in [
        ("AAT_Sweden.8", (4_320, 4_320)),
        ("AAT_Sweden.9", (18_720, 20_399)),
        ("AAT_Sweden.3", (2_400, 2_879)),
    ] {
        assert!(
            cat.event_calls
                .iter()
                .filter(|call| call.target.as_deref() == Some(id))
                .any(|call| DelaySpec::from_call(&cat, call).bounds() == Ok(expected)),
            "{id}"
        );
    }
}

#[test]
fn scalar_and_tagged_calls_do_not_gain_unverified_schedules() {
    let source = "add_namespace = demo
        country_event = { id=demo.1 immediate={
            country_event = tagged{ id=demo.2 days=1 }
            country_event = demo.3
        } }";
    let mut cat = events::Catalog::default();
    assert!(cat.add_text("demo.txt".into(), events::FileKind::Events, source));
    cat.finish();
    assert_eq!(cat.event_calls.len(), 2);
    for call in &cat.event_calls {
        assert!(matches!(
            DelaySpec::from_call(&cat, call),
            DelaySpec::Unresolved { .. }
        ));
    }
}

#[test]
fn checkpoint_roundtrip_preserves_gaps_and_fifo_order() {
    let mut queue = EventQueue::new();
    assert_eq!(queue.enqueue_at(GameHour(8), "first tie"), Ok(0));
    assert_eq!(queue.enqueue_at(GameHour(1), "popped"), Ok(1));
    assert_eq!(queue.enqueue_at(GameHour(8), "second tie"), Ok(2));
    assert_eq!(queue.enqueue_at(GameHour(12), "late"), Ok(3));
    assert_eq!(queue.pop_due(GameHour(1)).unwrap().sequence, 1);
    let saved = queue.checkpoint();
    assert_eq!(saved.next_sequence, 4);
    assert_eq!(
        saved.events.iter().map(|e| e.sequence).collect::<Vec<_>>(),
        vec![0, 2, 3]
    );
    let mut resumed = EventQueue::from_checkpoint(saved).unwrap();
    assert_eq!(resumed.enqueue_at(GameHour(8), "third tie"), Ok(4));
    let mut result = Vec::new();
    while let Some(event) = resumed.pop_due(GameHour(100)) {
        result.push((event.due, event.sequence, event.payload));
    }
    assert_eq!(
        result,
        vec![
            (GameHour(8), 0, "first tie"),
            (GameHour(8), 2, "second tie"),
            (GameHour(8), 4, "third tie"),
            (GameHour(12), 3, "late")
        ]
    );
    let mut empty = EventQueue::from_checkpoint(resumed.into_checkpoint()).unwrap();
    assert_eq!(empty.enqueue_at(GameHour(0), "after empty restart"), Ok(5));
}

#[test]
fn checkpoint_validates_global_sequence_identifiers_and_boundaries() {
    let event = |due, sequence| QueuedEvent {
        due: GameHour(due),
        sequence,
        payload: (),
    };
    let duplicate = QueueCheckpoint {
        next_sequence: 10,
        events: vec![event(1, 2), event(3, 2)],
    };
    assert!(matches!(
        EventQueue::from_checkpoint(duplicate),
        Err(CheckpointError::DuplicateSequence { sequence: 2 })
    ));
    for boundary in [0, 1, u64::MAX] {
        let invalid = QueueCheckpoint {
            next_sequence: boundary,
            events: vec![event(1, boundary)],
        };
        assert!(matches!(
            EventQueue::from_checkpoint(invalid),
            Err(CheckpointError::SequenceOutOfBounds { .. })
        ));
    }
    let exhausted = QueueCheckpoint {
        next_sequence: u64::MAX,
        events: vec![event(5, u64::MAX - 1)],
    };
    let mut exhausted = EventQueue::from_checkpoint(exhausted).unwrap();
    assert_eq!(
        exhausted.enqueue_at(GameHour(3), ()),
        Err(TimingError::SequenceExhausted)
    );
    assert_eq!(exhausted.len(), 1);
    assert_eq!(
        exhausted.pop_due(GameHour(5)).unwrap().sequence,
        u64::MAX - 1
    );
    assert_eq!(exhausted.into_checkpoint().next_sequence, u64::MAX);
}

#[test]
fn checkpoint_restores_unordered_records_and_moves_nonclone_payloads() {
    #[derive(Debug)]
    struct NonClone(u8);
    let mut queue = EventQueue::new();
    queue.enqueue_at(GameHour(9), NonClone(1)).unwrap();
    queue.enqueue_at(GameHour(3), NonClone(2)).unwrap();
    queue.enqueue_at(GameHour(9), NonClone(3)).unwrap();
    let mut checkpoint = queue.into_checkpoint();
    checkpoint.events.reverse();
    let mut queue = EventQueue::from_checkpoint(checkpoint).unwrap();
    assert_eq!(queue.pop_due(GameHour(9)).unwrap().payload.0, 2);
    assert_eq!(queue.pop_due(GameHour(9)).unwrap().payload.0, 1);
    assert_eq!(queue.pop_due(GameHour(9)).unwrap().payload.0, 3);
    assert!(queue.is_empty());
}

#[test]
fn civil_calendar_has_explicit_epoch_and_leap_policy() {
    let feb28 = DateLabel::new(1936, 2, 28);
    let feb29 = DateLabel::new(1936, 2, 29);
    let march1 = DateLabel::new(1936, 3, 1);
    let gregorian = CivilCalendar::new(feb28, LeapPolicy::Gregorian).unwrap();
    let no_leap = CivilCalendar::new(feb28, LeapPolicy::NoLeap).unwrap();
    assert_eq!(gregorian.epoch(), feb28);
    assert_eq!(gregorian.leap_policy(), LeapPolicy::Gregorian);
    assert_eq!(no_leap.leap_policy(), LeapPolicy::NoLeap);
    assert_eq!(gregorian.ordinal(feb28), Some(0));
    assert_eq!(gregorian.ordinal(feb29), Some(1));
    assert_eq!(gregorian.ordinal(march1), Some(2));
    assert_eq!(no_leap.ordinal(feb29), None);
    assert_eq!(no_leap.ordinal(march1), Some(1));
    for (calendar, tomorrow) in [(gregorian, feb29), (no_leap, march1)] {
        let last_hour = ClockLabel::new(feb28, 23).to_hour(&calendar).unwrap();
        assert_eq!(last_hour, GameHour(23));
        assert_eq!(
            ClockLabel::from_hour(last_hour.checked_add(1).unwrap(), &calendar),
            Ok(ClockLabel::new(tomorrow, 0))
        );
    }
    let gregorian = CivilCalendar::new(DateLabel::new(1600, 1, 1), LeapPolicy::Gregorian).unwrap();
    let no_leap = CivilCalendar::new(DateLabel::new(1600, 1, 1), LeapPolicy::NoLeap).unwrap();
    assert_eq!(gregorian.ordinal(DateLabel::new(2000, 1, 1)), Some(146_097));
    assert_eq!(no_leap.ordinal(DateLabel::new(2000, 1, 1)), Some(146_000));
    for (year, leap) in [
        (1700, false),
        (1800, false),
        (1900, false),
        (2000, true),
        (2100, false),
        (2400, true),
    ] {
        assert_eq!(
            gregorian.ordinal(DateLabel::new(year, 2, 29)).is_some(),
            leap
        );
        let a = gregorian.ordinal(DateLabel::new(year, 2, 28)).unwrap();
        let b = gregorian.ordinal(DateLabel::new(year, 3, 1)).unwrap();
        assert_eq!(b - a, if leap { 2 } else { 1 });
    }
    let dec = DateLabel::new(1936, 12, 31);
    for policy in [LeapPolicy::Gregorian, LeapPolicy::NoLeap] {
        let calendar = CivilCalendar::new(dec, policy).unwrap();
        assert_eq!(calendar.date(1), Some(DateLabel::new(1937, 1, 1)));
        assert_eq!(
            ClockLabel::from_hour(GameHour(24), &calendar),
            Ok(ClockLabel::new(DateLabel::new(1937, 1, 1), 0))
        );
    }
}

#[test]
fn civil_calendar_rejects_invalid_dates_pre_epoch_and_overflow() {
    let invalid = [
        DateLabel::new(0, 1, 1),
        DateLabel::new(1936, 0, 1),
        DateLabel::new(1936, 13, 1),
        DateLabel::new(1936, 4, 31),
        DateLabel::new(1936, 2, 30),
        DateLabel::new(1936, 1, 0),
    ];
    for policy in [LeapPolicy::Gregorian, LeapPolicy::NoLeap] {
        let calendar = CivilCalendar::new(DateLabel::new(1936, 1, 1), policy).unwrap();
        for date in invalid {
            assert_eq!(
                CivilCalendar::new(date, policy),
                Err(TimingError::InvalidClockLabel)
            );
            assert_eq!(calendar.ordinal(date), None);
        }
        assert_eq!(calendar.ordinal(DateLabel::new(1935, 12, 31)), None);
        assert_eq!(
            ClockLabel::new(DateLabel::new(1936, 4, 31), 0).to_hour(&calendar),
            Err(TimingError::CalendarDateUnavailable)
        );
        assert_eq!(
            ClockLabel::new(calendar.epoch(), 24).to_hour(&calendar),
            Err(TimingError::InvalidClockLabel)
        );
        assert_eq!(calendar.date(u64::MAX), None);
        assert_eq!(
            ClockLabel::from_hour(GameHour(u64::MAX), &calendar),
            Err(TimingError::CalendarDateUnavailable)
        );
        let last = DateLabel::new(u32::MAX, 12, 31);
        let last_ordinal = calendar.ordinal(last).unwrap();
        assert_eq!(calendar.date(last_ordinal), Some(last));
        assert_eq!(calendar.date(last_ordinal + 1), None);
        let last_hour = ClockLabel::new(last, 23).to_hour(&calendar).unwrap();
        assert_eq!(
            ClockLabel::from_hour(last_hour, &calendar),
            Ok(ClockLabel::new(last, 23))
        );
        assert_eq!(
            ClockLabel::from_hour(last_hour.checked_add(1).unwrap(), &calendar),
            Err(TimingError::CalendarDateUnavailable)
        );
        let final_epoch = CivilCalendar::new(last, policy).unwrap();
        assert_eq!(final_epoch.date(0), Some(last));
        assert_eq!(final_epoch.date(1), None);
    }
    assert_eq!(
        CivilCalendar::new(DateLabel::new(2000, 2, 29), LeapPolicy::NoLeap),
        Err(TimingError::InvalidClockLabel)
    );
    // Arbitrary CalendarRules providers still hit checked multiplication.
    struct Oversized;
    impl CalendarRules for Oversized {
        fn ordinal(&self, _: DateLabel) -> Option<u64> {
            Some(u64::MAX)
        }
        fn date(&self, _: u64) -> Option<DateLabel> {
            None
        }
    }
    assert_eq!(
        ClockLabel::new(DateLabel::new(1, 1, 1), 0).to_hour(&Oversized),
        Err(TimingError::HourOverflow)
    );
}

#[test]
fn civil_calendar_ordinal_and_hour_roundtrip_across_entire_supported_domain() {
    for policy in [LeapPolicy::Gregorian, LeapPolicy::NoLeap] {
        let calendar = CivilCalendar::new(DateLabel::new(1, 1, 1), policy).unwrap();
        let maximum = calendar.ordinal(DateLabel::new(u32::MAX, 12, 31)).unwrap();
        let mut random = 0x9286_5612_0800_0043u64;
        // Deterministic full-domain samples, including endpoints and high years.
        for offset in 0..10_000 {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
            let ordinal = match offset {
                0 => 0,
                1 => maximum,
                _ => random % (maximum + 1),
            };
            let label = calendar.date(ordinal).unwrap();
            assert_eq!(calendar.ordinal(label), Some(ordinal));
            let clock = ClockLabel::new(label, (random % 24) as u8);
            let hour = clock.to_hour(&calendar).unwrap();
            assert_eq!(hour.0, ordinal * 24 + u64::from(clock.hour));
            assert_eq!(ClockLabel::from_hour(hour, &calendar), Ok(clock));
        }
    }
}
