//! A one-way UDP link for repeatable tests. Delay is in simulation time.
//! Only one packet is ever in the kernel at once. Attach the simulated
//! delivery time to its actual received bytes, regardless of UDP ordering.
use std::collections::VecDeque;
use std::io::{self, ErrorKind};
use std::net::{Ipv4Addr, UdpSocket};
use std::time::Duration;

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
    sender: UdpSocket,
    receiver: UdpSocket,
    pending: VecDeque<Datagram>,
    conditions: Conditions,
    traffic: Traffic,
}

impl Link {
    pub fn new(conditions: Conditions) -> io::Result<Self> {
        let bind = || UdpSocket::bind((Ipv4Addr::LOCALHOST, 0));
        let sender = bind()?;
        let receiver = bind()?;
        sender.connect(receiver.local_addr()?)?;
        receiver.connect(sender.local_addr()?)?;
        receiver.set_read_timeout(Some(Duration::from_secs(2)))?;
        Ok(Self {
            sender,
            receiver,
            pending: VecDeque::with_capacity(QUEUE),
            conditions,
            traffic: Traffic::default(),
        })
    }

    pub fn traffic(&self) -> &Traffic {
        &self.traffic
    }

    pub fn send(&mut self, now_ms: u32, packet: &[u8]) -> io::Result<()> {
        if packet.is_empty() || packet.len() > MAX || self.pending.len() == QUEUE {
            return Err(ErrorKind::InvalidInput.into());
        }
        let due = now_ms
            .checked_add(self.conditions.one_way_ms)
            .ok_or(ErrorKind::InvalidInput)?;
        if self.sender.send(packet)? != packet.len() {
            return Err(ErrorKind::WriteZero.into());
        }
        let mut data = [0; MAX];
        let len = self.receiver.recv(&mut data)?;
        if &data[..len] != packet {
            return Err(ErrorKind::InvalidData.into());
        }
        self.traffic.bytes += len as u64;
        self.traffic.packets += 1;
        let lost = self
            .conditions
            .lose_every
            .is_some_and(|n| self.traffic.packets.is_multiple_of(n.get()));
        self.traffic.lost += u32::from(lost);
        if !lost {
            self.pending.push_back(Datagram { due, len, data });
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
    fn the_kernel_is_drained_before_another_simulated_send() -> io::Result<()> {
        let mut link = Link::new(Conditions {
            one_way_ms: 40,
            lose_every: None,
        })?;
        link.send(0, b"old")?;
        link.receiver.set_nonblocking(true)?;
        assert_eq!(
            link.receiver.peek(&mut [0; MAX]).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
        assert_eq!(link.receive(40).unwrap().bytes(), b"old");
        Ok(())
    }
}
