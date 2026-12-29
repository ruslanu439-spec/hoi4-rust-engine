use hoi4_data_engine::scheduler::{
    CalendarMonthSeries, CalendarMonthSeriesError, CivilCalendar, ClockLabel, DateLabel, GameHour,
    LeapPolicy, TimingError,
};
fn date(y: u32, m: u8, d: u8) -> DateLabel {
    DateLabel::new(y, m, d)
}
fn label(y: u32, m: u8, d: u8, h: u8) -> ClockLabel {
    ClockLabel::new(date(y, m, d), h)
}

#[test]
fn gregorian_century_and_noleap_months_preserve_anchor_day_and_hour() {
    for (year, policy, february_days) in [
        (1900, LeapPolicy::Gregorian, 28),
        (2000, LeapPolicy::Gregorian, 29),
        (2000, LeapPolicy::NoLeap, 28),
    ] {
        let calendar = CivilCalendar::new(date(year - 1, 12, 31), policy).unwrap();
        let series = CalendarMonthSeries::new(calendar, label(year, 1, 28, 5), 4).unwrap();
        assert_eq!(series.calendar(), calendar);
        assert_eq!(series.first_label(), label(year, 1, 28, 5));
        assert_eq!(series.count(), 4);
        let hours: Vec<_> = (0..4).map(|i| series.due_at(i).unwrap()).collect();
        assert_eq!(
            hours,
            (1..=4)
                .map(|month| label(year, month, 28, 5).to_hour(&calendar).unwrap())
                .collect::<Vec<_>>()
        );
        assert_eq!(hours[1].0 - hours[0].0, 31 * 24);
        assert_eq!(hours[2].0 - hours[1].0, february_days * 24);
        assert_eq!(hours[3].0 - hours[2].0, 31 * 24);
        assert_eq!(series.first_due(), hours[0]);
        assert_eq!(series.last_due(), hours[3]);
        for (i, due) in hours.iter().copied().enumerate() {
            assert_eq!(series.index_of(due), Some(i as u64));
            assert!(series.contains(due));
            assert_eq!(series.next_after(due), hours.get(i + 1).copied());
            assert_eq!(series.count_through(due), i as u64 + 1);
            assert_eq!(series.count_through(GameHour(due.0 - 1)), i as u64);
            assert!(!series.contains(GameHour(due.0 + 1)));
            assert_eq!(series.index_of(GameHour(due.0 + 1)), None);
            assert_eq!(series.next_after(GameHour(due.0 + 1)), None);
        }
        assert_eq!(series.due_at(4), None);
        assert_eq!(series.count_through(GameHour(u64::MAX)), 4);
    }
}

#[test]
fn arbitrary_epoch_year_rollover_and_exact_membership() {
    let calendar = CivilCalendar::new(date(1936, 11, 18), LeapPolicy::Gregorian).unwrap();
    let s = CalendarMonthSeries::new(calendar, label(1936, 12, 1, 23), 3).unwrap();
    for (i, expected) in [
        (0, label(1936, 12, 1, 23)),
        (1, label(1937, 1, 1, 23)),
        (2, label(1937, 2, 1, 23)),
    ] {
        let due = expected.to_hour(&calendar).unwrap();
        assert_eq!(s.due_at(i), Some(due));
        assert_eq!(s.index_of(due), Some(i));
        assert_eq!(ClockLabel::from_hour(due, &calendar).unwrap(), expected);
    }
    let mid = label(1937, 1, 15, 4).to_hour(&calendar).unwrap();
    assert_eq!(s.count_through(mid), 2);
    assert!(!s.contains(mid));
    assert_eq!(s.next_after(mid), None);
    let first_at_epoch = CalendarMonthSeries::new(calendar, label(1936, 11, 18, 0), 1).unwrap();
    assert_eq!(first_at_epoch.first_due(), GameHour(0));
    assert_eq!(first_at_epoch.last_due(), GameHour(0));
    assert!(first_at_epoch.contains(GameHour(0)));
    assert_eq!(first_at_epoch.next_after(GameHour(0)), None);
}

#[test]
fn invalid_day_hour_count_epoch_and_year_end_fail_before_series_exists() {
    use CalendarMonthSeriesError::*;
    let calendar = CivilCalendar::new(date(1936, 1, 15), LeapPolicy::Gregorian).unwrap();
    assert_eq!(
        CalendarMonthSeries::new(calendar, label(1936, 1, 15, 0), 0),
        Err(Empty)
    );
    for day in [0, 29, 30, 31] {
        assert_eq!(
            CalendarMonthSeries::new(calendar, label(1936, 3, day, 0), 2),
            Err(UnsupportedAnchorDay(day))
        );
    }
    assert_eq!(
        CalendarMonthSeries::new(calendar, label(1936, 1, 15, 24), 2),
        Err(Timing(TimingError::InvalidClockLabel))
    );
    assert_eq!(
        CalendarMonthSeries::new(calendar, label(1936, 13, 15, 0), 2),
        Err(Timing(TimingError::InvalidClockLabel))
    );
    assert_eq!(
        CalendarMonthSeries::new(calendar, label(1936, 1, 14, 23), 2),
        Err(Timing(TimingError::CalendarDateUnavailable))
    );
    assert_eq!(
        CalendarMonthSeries::new(calendar, label(1936, 1, 15, 0), u64::MAX),
        Err(Timing(TimingError::CalendarDateUnavailable))
    );
    let edge = CivilCalendar::new(date(u32::MAX, 11, 1), LeapPolicy::NoLeap).unwrap();
    let last = CalendarMonthSeries::new(edge, label(u32::MAX, 12, 28, 23), 1).unwrap();
    assert_eq!(
        ClockLabel::from_hour(last.last_due(), &edge).unwrap(),
        label(u32::MAX, 12, 28, 23)
    );
    assert_eq!(
        CalendarMonthSeries::new(edge, label(u32::MAX, 12, 28, 23), 2),
        Err(Timing(TimingError::CalendarDateUnavailable))
    );
}

#[test]
fn billion_occurrences_are_constant_size_and_randomly_indexable() {
    fn copy_eq<T: Copy + Eq>(v: T) -> T {
        v
    }
    let calendar = CivilCalendar::new(date(1, 1, 1), LeapPolicy::Gregorian).unwrap();
    let series =
        copy_eq(CalendarMonthSeries::new(calendar, label(1, 1, 1, 0), 1_000_000_000).unwrap());
    assert!(std::mem::size_of::<CalendarMonthSeries>() <= 128);
    assert_eq!(series.count(), 1_000_000_000);
    let last = series.due_at(999_999_999).unwrap();
    assert_eq!(
        ClockLabel::from_hour(last, &calendar).unwrap(),
        label(83_333_334, 4, 1, 0)
    );
    let mid = series.due_at(500_000_000).unwrap();
    assert_eq!(series.index_of(mid), Some(500_000_000));
    assert_eq!(series.next_after(mid), series.due_at(500_000_001));
    assert_eq!(series.count_through(mid), 500_000_001);
    assert_eq!(series.count_through(last), series.count());
    assert_eq!(series.due_at(series.count()), None);
}
