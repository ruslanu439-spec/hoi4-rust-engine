//! Deterministic, in-memory scenario runner. Each explicitly scheduled action commits atomically.
use crate::{
    effects::{RuntimeFacts, execute_with_global_flag_draft},
    runtime::{RuntimeAction, RuntimeWorld},
    scheduler::{EventQueue, GameHour},
    script::{Entry, parse},
    triggers::Scope,
};

#[derive(Debug)]
enum Target {
    Country(String),
    State(u32),
}
#[derive(Debug)]
struct Action {
    target: Target,
    line: usize,
    body: Vec<Entry>,
    repeat: Option<Repeat>,
    relation_projection: bool,
}

#[derive(Debug, Clone, Copy)]
struct Repeat {
    interval: u64,
    end: GameHour,
}

pub struct Timeline {
    world: RuntimeWorld,
    queue: EventQueue<Action>,
    now: GameHour,
    failure: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Receipt {
    pub hour: GameHour,
    pub line: usize,
    pub applied: usize,
}

#[derive(Debug)]
pub struct AdvanceBatch {
    pub receipts: Vec<Receipt>,
    /// True if no pending occurrence is due at or before the requested hour.
    pub reached_end: bool,
}

impl Timeline {
    /// Declarations precede references. Times are absolute, ties use file order.
    pub fn from_text(source: &str) -> Result<Self, String> {
        Self::parse_with_world(RuntimeWorld::default(), source, true)
    }

    /// Schedule explicit effects against an existing world without changing its roster.
    pub fn from_world(world: RuntimeWorld, source: &str) -> Result<Self, String> {
        Self::parse_with_world(world, source, false)
    }

    fn parse_with_world(
        world: RuntimeWorld,
        source: &str,
        declarations: bool,
    ) -> Result<Self, String> {
        let mut t = Self {
            world,
            queue: EventQueue::new(),
            now: GameHour(0),
            failure: None,
        };
        for (index, raw) in source.trim_start_matches('\u{feff}').lines().enumerate() {
            let s = raw.trim();
            if s.is_empty() || s.starts_with('#') {
                continue;
            }
            if !declarations && matches!(s.split_whitespace().next(), Some("country" | "state")) {
                return Err(format!(
                    "line {}: declarations are not allowed in a loaded world",
                    index + 1
                ));
            }
            t.read_line(index + 1, s)
                .map_err(|e| format!("line {}: {e}", index + 1))?;
        }
        Ok(t)
    }

    fn read_line(&mut self, line: usize, s: &str) -> Result<(), String> {
        let (first, rest) = s
            .split_once(char::is_whitespace)
            .ok_or("expected declaration or timed action")?;
        let rest = rest.trim_start();
        match first {
            "country" => {
                if rest.len() != 3 || !rest.bytes().all(|b| b.is_ascii_uppercase()) {
                    return Err("expected three uppercase letters".into());
                }
                if self.world.countries.contains_key(rest) {
                    return Err("duplicate country".into());
                }
                self.world.insert_country(rest, &Default::default());
            }
            "state" => {
                let id = rest.parse::<u32>().map_err(|_| "invalid state id")?;
                if id == 0 || self.world.states.contains_key(&id) {
                    return Err("invalid or duplicate state".into());
                }
                let mut f = RuntimeFacts::default();
                f.triggers.scope = Scope::State;
                f.triggers.state.id = Some(id);
                self.world.states.insert(id, f);
            }
            "relation" => {
                let (hour, rest) = number(rest, "invalid relation hour")?;
                self.schedule(GameHour(hour), line, rest, None, true)?;
            }
            "every" => {
                let (interval, rest) = number(rest, "invalid interval")?;
                let (start, rest) = number(rest, "invalid first hour")?;
                let (end, rest) = number(rest, "invalid last hour")?;
                if interval == 0 || start > end {
                    return Err("interval must be positive and first hour <= last hour".into());
                }
                self.schedule(
                    GameHour(start),
                    line,
                    rest,
                    Some(Repeat {
                        interval,
                        end: GameHour(end),
                    }),
                    false,
                )?;
            }
            _ => {
                let hour = GameHour(first.parse().map_err(|_| "invalid hour")?);
                self.schedule(hour, line, rest, None, false)?;
            }
        }
        Ok(())
    }

    fn schedule(
        &mut self,
        hour: GameHour,
        line: usize,
        rest: &str,
        repeat: Option<Repeat>,
        relation_projection: bool,
    ) -> Result<(), String> {
        let (name, script) = rest
            .split_once(char::is_whitespace)
            .ok_or("expected target and effects")?;
        let target = if self.world.countries.contains_key(name) {
            Target::Country(name.into())
        } else if let Ok(id) = name.parse::<u32>()
            && self.world.states.contains_key(&id)
        {
            Target::State(id)
        } else {
            return Err(format!("unknown target {name}"));
        };
        let body = parse(script)?;
        if body.is_empty() {
            return Err("empty action".into());
        }
        self.queue
            .enqueue_at(
                hour,
                Action {
                    target,
                    line,
                    body,
                    repeat,
                    relation_projection,
                },
            )
            .map_err(|e| format!("{e:?}"))?;
        Ok(())
    }

    pub fn world(&self) -> &RuntimeWorld {
        &self.world
    }
    pub fn now(&self) -> GameHour {
        self.now
    }
    /// Number of scheduled entries; a recurring series holds only its next occurrence.
    pub fn pending(&self) -> usize {
        self.queue.len()
    }
    pub fn next_hour(&self) -> Option<GameHour> {
        self.queue.next_due_at()
    }

    /// A failed action leaves the world facts unchanged and permanently stops this run.
    /// Earlier successful actions, including those at the same hour, remain committed.
    pub fn advance_to(&mut self, end: GameHour) -> Result<Vec<Receipt>, String> {
        Ok(self.advance_budgeted(end, usize::MAX)?.receipts)
    }

    /// Execute at most max_actions due occurrences. When work remains, the
    /// clock stays at the last committed action, even when the next is tied.
    /// Resume using the same or a later end without replaying old actions.
    pub fn advance_budgeted(
        &mut self,
        end: GameHour,
        max_actions: usize,
    ) -> Result<AdvanceBatch, String> {
        if let Some(e) = &self.failure {
            return Err(e.clone());
        }
        if end < self.now {
            return Err("cannot go back in time".into());
        }
        if max_actions == 0 {
            return Err("action budget must be positive".into());
        }
        let mut log = Vec::new();
        while log.len() < max_actions
            && let Some(event) = self.queue.pop_due(end)
        {
            self.now = event.due;
            let action = event.payload;
            let Action {
                target,
                line,
                body,
                repeat,
                relation_projection,
            } = &action;
            if *relation_projection {
                // Explicit one-shot projection only, not complete effect or
                // gameplay execution. The world API validates the whole group
                // before committing any relation observations.
                let scoped = match target {
                    Target::Country(tag) => RuntimeAction::Country(tag, body),
                    Target::State(id) => RuntimeAction::State(*id, body),
                };
                match self.world.project_literal_state_relations(&[scoped]) {
                    Ok(applied) => log.push(Receipt {
                        hour: self.now,
                        line: *line,
                        applied,
                    }),
                    Err(e) => {
                        let error = format!(
                            "hour {}, line {line}: relation projection failed: {e}; action rolled back",
                            self.now.0
                        );
                        self.failure = Some(error.clone());
                        return Err(error);
                    }
                }
                continue;
            }
            let facts = match target {
                Target::Country(tag) => self.world.countries.get_mut(tag),
                Target::State(id) => self.world.states.get_mut(id),
            }
            .expect("validated, immutable roster");
            let mut draft = facts.clone();
            let mut staged_globals = std::collections::BTreeMap::new();
            let report = execute_with_global_flag_draft(
                body,
                &mut draft,
                &self.world.global_flags,
                &mut staged_globals,
            );
            if let Some(halt) = report.halt {
                let error = format!(
                    "hour {}, line {line}, {target:?}: {:?} at {:?}; action rolled back",
                    self.now.0, halt.reason, halt.path
                );
                self.failure = Some(error.clone());
                return Err(error);
            }
            let receipt = Receipt {
                hour: self.now,
                line: *line,
                applied: report.applied,
            };
            // Re-use the parsed AST; at most one queued occurrence per series.
            // If a later occurrence ties, it follows previously queued actions.
            if let Some(repeat) = repeat
                && let Ok(next) = self.now.checked_add(repeat.interval)
                && next <= repeat.end
                && let Err(e) = self.queue.enqueue_at(next, action)
            {
                let error = format!(
                    "hour {}: recurrence scheduling failed: {e:?}; action rolled back",
                    self.now.0
                );
                self.failure = Some(error.clone());
                return Err(error);
            }
            *facts = draft;
            self.world.global_flags.extend(staged_globals);
            log.push(receipt);
        }
        let reached_end = self.queue.next_due_at().is_none_or(|due| due > end);
        if reached_end {
            self.now = end;
        }
        Ok(AdvanceBatch {
            receipts: log,
            reached_end,
        })
    }
}

fn number<'a>(input: &'a str, error: &str) -> Result<(u64, &'a str), String> {
    let (field, rest) = input
        .split_once(char::is_whitespace)
        .ok_or_else(|| error.to_owned())?;
    Ok((
        field.parse().map_err(|_| error.to_owned())?,
        rest.trim_start(),
    ))
}
