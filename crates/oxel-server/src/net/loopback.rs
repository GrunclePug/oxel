//! Deterministic delay, isolated loss and reordering above local QUIC.
//! The harness attaches time to received application frames.
use crate::net::transport::{Delivery, Direction, LocalIssuer, Quinn, Transport};
use std::collections::VecDeque;
use std::io::{self, ErrorKind};
use std::rc::Rc;

pub const MAX: usize = 1200;
const QUEUE: usize = 64;

#[derive(Clone, Copy)]
pub struct Conditions {
    pub one_way_ms: u32,
    pub lose_every: Option<std::num::NonZeroU32>,
}

#[derive(Default)]
pub struct Traffic {
    pub packets: u32,
    pub lost: u32,
    pub reordered: u32,
    pub bytes: u64,
}

pub struct Datagram {
    due: u32,
    len: usize,
    data: [u8; MAX],
}

impl Datagram {
    pub fn bytes(&self) -> &[u8] {
        &self.data[..self.len]
    }
}

pub struct Link {
    peer: Rc<dyn Transport>,
    way: Direction,
    reorder: bool,
    pending: VecDeque<Datagram>,
    conditions: Conditions,
    traffic: Traffic,
}

impl Link {
    pub fn new(conditions: Conditions) -> io::Result<Self> {
        let issuer = LocalIssuer(0);
        let (_, peer) = Quinn::connect(&issuer, &issuer.ticket())?;
        Ok(Self::over(Rc::new(peer), Direction::ToHost, conditions))
    }

    pub fn over(peer: Rc<dyn Transport>, way: Direction, conditions: Conditions) -> Self {
        Self {
            peer,
            way,
            reorder: false,
            pending: VecDeque::with_capacity(QUEUE),
            conditions,
            traffic: Traffic::default(),
        }
    }

    pub fn reorder(&mut self) {
        self.reorder = true;
    }

    /// Each ordered message occupies one slot, including after an isolated
    /// loss. Check the whole publication fits before sending its header.
    pub fn remaining(&self) -> usize {
        QUEUE - self.pending.len()
    }

    pub fn traffic(&self) -> &Traffic {
        &self.traffic
    }

    pub fn send(&mut self, now_ms: u32, packet: &[u8]) -> io::Result<()> {
        self.transmit(now_ms, packet, Delivery::Latest)
    }

    fn transmit(&mut self, now_ms: u32, packet: &[u8], delivery: Delivery) -> io::Result<()> {
        if packet.is_empty() || packet.len() > MAX || self.pending.len() == QUEUE {
            return Err(ErrorKind::InvalidInput.into());
        }
        let due = now_ms
            .checked_add(self.conditions.one_way_ms)
            .ok_or(ErrorKind::InvalidInput)?;
        let received = self.peer.transfer(self.way, delivery, packet)?;
        if received != packet {
            return Err(ErrorKind::InvalidData.into());
        }
        let len = received.len();
        let mut data = [0; MAX];
        data[..len].copy_from_slice(&received);
        self.traffic.bytes += len as u64;
        self.traffic.packets += 1;
        let lost = self
            .conditions
            .lose_every
            .is_some_and(|n| self.traffic.packets.is_multiple_of(n.get()));
        self.traffic.lost += u32::from(lost);
        if !lost {
            let due = if delivery == Delivery::Ordered {
                self.pending.back().map_or(due, |last| due.max(last.due))
            } else if self.reorder && self.traffic.packets.is_multiple_of(11) {
                due.checked_add(65).ok_or(ErrorKind::InvalidInput)?
            } else {
                due
            };
            let index = self.pending.partition_point(|item| item.due <= due);
            self.traffic.reordered += u32::from(index < self.pending.len());
            self.pending.insert(index, Datagram { due, len, data });
        }
        Ok(())
    }

    /// A separate ordered stream in the rig. Charge a full round trip for
    /// a retry. The scripted isolated loss never drops two attempts in a row.
    pub fn ordered(&mut self, now_ms: u32, bytes: &[u8]) -> io::Result<()> {
        if self.conditions.lose_every.is_some_and(|n| n.get() == 1) {
            return Err(ErrorKind::InvalidInput.into());
        }
        let lost = self.traffic.lost;
        self.transmit(now_ms, bytes, Delivery::Ordered)?;
        if self.traffic.lost != lost {
            let again = self
                .conditions
                .one_way_ms
                .checked_mul(2)
                .and_then(|delay| now_ms.checked_add(delay))
                .ok_or(ErrorKind::InvalidInput)?;
            self.transmit(again, bytes, Delivery::Ordered)?;
        }
        Ok(())
    }

    pub fn receive(&mut self, now_ms: u32) -> Option<Datagram> {
        if self.pending.front()?.due > now_ms {
            return None;
        }
        self.pending.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_retry_holds_later_slices_in_order() -> io::Result<()> {
        let mut link = Link::new(Conditions {
            one_way_ms: 50,
            lose_every: std::num::NonZeroU32::new(3),
        })?;
        for data in *b"abcd" {
            link.ordered(0, &[data])?;
        }
        assert_eq!(link.receive(50).unwrap().bytes(), b"a");
        assert_eq!(link.receive(50).unwrap().bytes(), b"b");
        assert!(link.receive(149).is_none());
        assert_eq!(link.receive(150).unwrap().bytes(), b"c");
        assert_eq!(link.receive(150).unwrap().bytes(), b"d");
        assert_eq!(link.traffic().lost, 1);
        assert_eq!(link.traffic().bytes, 5);
        Ok(())
    }

    #[test]
    fn delayed_frames_keep_their_own_bytes() -> io::Result<()> {
        let mut link = Link::new(Conditions {
            one_way_ms: 40,
            lose_every: None,
        })?;
        link.reorder();
        for i in 1..=12 {
            link.send(i, &[i as u8])?;
        }
        for i in 1..=10 {
            assert_eq!(link.receive(50).unwrap().bytes(), &[i]);
        }
        assert_eq!(link.receive(52).unwrap().bytes(), &[12]);
        assert!(link.receive(115).is_none());
        assert_eq!(link.receive(116).unwrap().bytes(), &[11]);
        assert_eq!(link.traffic().reordered, 1);
        Ok(())
    }
}
