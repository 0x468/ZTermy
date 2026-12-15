use std::collections::VecDeque;

use bytes::Bytes;
use tokio::sync::mpsc;
use ztermy::terminal::GridSize;

use super::{Endpoint, Input, OUTPUT_CAPACITY, Output, Port, Reports};

enum Pending {
    Data(Vec<u8>),
    Resize(GridSize),
}

pub(super) struct Sink {
    pub window: u32,
    pub name: Option<String>,
    pub size: GridSize,
    output: mpsc::Sender<Output>,
    reports: Reports,
    queue: VecDeque<Pending>,
    pub pending: usize,
}

impl Sink {
    pub fn open(
        window: u32,
        name: Option<String>,
        endpoint: Endpoint,
        screen: Bytes,
    ) -> (Self, Port) {
        let size = endpoint.actual;
        let (output, receive) = mpsc::channel(OUTPUT_CAPACITY);
        output.try_send(Output::Opened).unwrap();
        if !screen.is_empty() {
            output.try_send(Output::Data(screen)).unwrap();
        }
        let port = Port {
            name: name.clone(),
            size,
            channels: (Input::Mux(endpoint.clone()), receive),
            endpoint,
        };
        let sink = Self {
            window,
            name,
            size,
            output,
            reports: Reports::default(),
            queue: VecDeque::new(),
            pending: 0,
        };
        (sink, port)
    }

    pub fn is_closed(&self) -> bool {
        self.output.is_closed()
    }

    // Keep reading other PTYs while this terminal parses a large batch. Bound
    // the aggregate backlog in the router, including the cost of empty frames.
    pub fn data(&mut self, host: &str, data: Bytes) {
        if self.output.is_closed() || data.is_empty() {
            return;
        }
        if self.queue.is_empty()
            && let Ok(slot) = self.output.try_reserve()
        {
            slot.send(packet(&mut self.reports, host, data));
            return;
        }
        self.pending += data.len();
        if let Some(Pending::Data(tail)) = self.queue.back_mut()
            && tail.len() < 128 * 1024
        {
            tail.extend_from_slice(&data);
        } else {
            self.pending += size_of::<Pending>();
            self.queue.push_back(Pending::Data(data.to_vec()));
        }
    }

    pub fn resize(&mut self, size: GridSize) {
        if self.size == size {
            return;
        }
        self.size = size;
        if self.queue.is_empty() && self.output.try_send(Output::Resized(size)).is_ok() {
            return;
        }
        self.pending += size_of::<Pending>();
        self.queue.push_back(Pending::Resize(size));
    }

    pub fn flush(&mut self, host: &str) {
        if self.output.is_closed() {
            self.queue.clear();
            self.pending = 0;
        }
        while !self.queue.is_empty()
            && let Ok(slot) = self.output.try_reserve()
        {
            self.pending -= size_of::<Pending>();
            let message = match self.queue.pop_front().unwrap() {
                Pending::Data(bytes) => {
                    self.pending -= bytes.len();
                    packet(&mut self.reports, host, bytes.into())
                }
                Pending::Resize(size) => Output::Resized(size),
            };
            slot.send(message);
        }
    }

    pub fn finish(mut self, host: &str, reason: String) {
        self.flush(host);
        if self.queue.is_empty() && self.output.try_send(Output::Closed(reason.clone())).is_ok() {
            return;
        }
        let host = host.to_owned();
        tokio::spawn(async move {
            while let Some(batch) = self.queue.pop_front() {
                let event = match batch {
                    Pending::Data(bytes) => packet(&mut self.reports, &host, bytes.into()),
                    Pending::Resize(size) => Output::Resized(size),
                };
                if self.output.send(event).await.is_err() {
                    return;
                }
            }
            let _ = self.output.send(Output::Closed(reason)).await;
        });
    }
}

fn packet(reports: &mut Reports, host: &str, data: Bytes) -> Output {
    let changes = reports.read(host, &data);
    if changes.is_empty() {
        Output::Data(data)
    } else {
        Output::Reported(data, changes)
    }
}
