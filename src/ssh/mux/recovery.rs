//! Replay only closed views over the existing control client. Output from
//! neighbouring panes must continue to flow between snapshot replies.
use super::{
    Control, Event,
    snapshot::{self, View},
    stream::{LIMIT, SESSION_LIMIT},
};
use bytes::Bytes;

pub(super) struct Batch {
    pending: std::vec::IntoIter<u32>,
    state: Step,
    marker: Option<Bytes>,
    rows: Vec<Bytes>,
    frame: usize,
    total: usize,
}

enum Step {
    Waiting,
    View,
    Saved(Option<View>),
    Screen(Option<View>, Vec<Bytes>),
}

impl Control {
    pub fn restore(&mut self, ids: Vec<u32>) -> String {
        // An earlier resize or select may still have a reply in flight.
        let mut commands = String::from("display-message -p zt-restore\n");
        for &id in &ids {
            commands.push_str(&snapshot::capture(id));
        }
        self.recovery = Some(Batch {
            pending: ids.into_iter(),
            state: Step::Waiting,
            marker: None,
            rows: Vec::new(),
            frame: 0,
            total: 0,
        });
        commands
    }
}

impl Batch {
    pub(super) fn done(&self) -> bool {
        self.pending.len() == 0
    }

    pub(super) fn consume(&mut self, line: &Bytes, events: &mut Vec<Event>) -> bool {
        if matches!(self.state, Step::Waiting) {
            if line.as_ref() != b"zt-restore" {
                return false;
            }
            self.state = Step::View;
            return true;
        }
        let Some(marker) = &self.marker else {
            if line.starts_with(b"%begin ") {
                self.marker = Some(line.slice(7..));
                return true;
            }
            return false;
        };
        let failed = line.strip_prefix(b"%error ") == Some(marker.as_ref());
        let expected = match &self.state {
            Step::Screen(Some(view), _) => Some(view.rows + view.history),
            _ => None,
        };
        if !failed
            && (line.strip_prefix(b"%end ") != Some(marker.as_ref())
                || self.frame <= LIMIT && expected.is_some_and(|n| self.rows.len() < n))
        {
            self.frame += line.len();
            if self.frame > LIMIT
                || self.total + self.frame > SESSION_LIMIT
                || self.rows.len() >= 10_000
            {
                // Drain oversized captures without disconnecting adjacent live shells.
                self.frame = LIMIT + 1;
            } else {
                self.rows.push(line.clone());
            }
            return true;
        }
        let failed = failed || self.frame > LIMIT;
        self.total += std::mem::take(&mut self.frame);
        self.marker = None;
        let rows = std::mem::take(&mut self.rows);
        // A PTY can disappear while the manager is open. Drain the remaining
        // replies for that pane without failing the live control client.
        self.state = match std::mem::replace(&mut self.state, Step::View) {
            Step::Waiting => unreachable!(),
            Step::View => Step::Saved(
                rows.first()
                    .and_then(|row| View::parse(row).ok())
                    .filter(|v| !failed && Some(&v.pane) == self.pending.as_slice().first()),
            ),
            Step::Saved(view) => Step::Screen(view.filter(|_| !failed), rows),
            Step::Screen(view, saved) => {
                self.pending.next();
                if let Some(view) = view
                    && !failed
                    && Some(rows.len()) == expected
                {
                    events.push(Event::Recovered(
                        view.pane,
                        view.render(&rows, &saved).into(),
                    ));
                }
                if self.done() {
                    events.push(Event::RecoveryDone);
                }
                Step::View
            }
        };
        true
    }
}

#[test]
fn recovery_keeps_other_panes_live_and_drains_a_vanished_pane() {
    let mut control = Control {
        identity: Default::default(),
        client: Default::default(),
        windows: Vec::new(),
        lines: Default::default(),
        recovery: None,
    };
    control.restore(vec![7, 8]);
    let mut events = Vec::new();
    let reply = b"%begin 1 2 1\nzt-restore\n%end 1 2 1\n\
        %begin 1 3 1\n%7 2 0 1 0 1 0 0 0 0 0 0\n%end 1 3 1\n\
        %output %4 still-here\n%begin 1 4 1\n%end 1 4 1\n\
        %begin 1 5 1\n%output %7 hello\n%end 1 5 1\n%end 1 5 1\n%output %7 live\n\
        %begin 1 6 1\n%error 1 6 1\n%begin 1 7 1\n%error 1 7 1\n%begin 1 8 1\n%error 1 8 1\n";
    for data in reply.chunks(9) {
        events.extend(control.receive(data).unwrap());
    }
    assert!(
        matches!(events.as_slice(),[Event::Data(4,_),Event::Recovered(7,screen),Event::Data(7,data),Event::RecoveryDone] if data=="live" && String::from_utf8_lossy(screen).contains("%output %7 hello"))
    );
}
