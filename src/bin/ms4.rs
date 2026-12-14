//! Fender MS-4 footswitch as a MIDI controller: `pedalboard-ms4 [serial port]`.
//!
//! The MS-4 talks over its jack's tip: a one-wire serial bus at 31250 baud
//! that also powers it (protocol: github.com/nodep/fender_foot). This reads
//! it through a USB serial adapter and an interface board, and plays its
//! four buttons as CC 49–52 on a MIDI port of its own, "MS-4 Footswitch":
//! the pedalboard listens to every MIDI input, so they are its footswitches
//! 1–4 (docs/MIDI.md) with nothing to set up.
//!
//! Every message of the pedal is answered with an ACK; without it the pedal
//! sends the message again, and stays on its start screen ("u-3").

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;

use anyhow::{anyhow, Context, Result};
use midir::os::unix::VirtualOutput;
use midir::MidiOutput;

/// The ESP-Prog's UART (second channel of its FT2232)
const PORT: &str = "/dev/serial/by-id/usb-FTDI_Dual_RS232-HS-if01-port0";
const BAUD: libc::speed_t = 31_250;
const ACK: u8 = 0xFD;
/// CC of footswitch 1 (docs/MIDI.md)
const FIRST_CC: u8 = 49;
const BUTTONS: usize = 4;

/// A button pressed or released, buttons counted from 0
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Edge {
    button: usize,
    down: bool,
}

/// Puts the pedal's bytes back into messages, and its messages into button
/// edges
#[derive(Default)]
struct Decoder {
    message: Vec<u8>,
    down: [bool; BUTTONS],
}

impl Decoder {
    /// One byte from the pedal. `true` once it ends a message with a good
    /// checksum, which must be acknowledged, with the buttons that changed.
    /// The pedal sends a message again when the ACK is late: a button
    /// already in the state it reports gives no edge.
    fn push(&mut self, byte: u8) -> (bool, Vec<Edge>) {
        // Only a command byte has its high bit set
        if byte & 0x80 != 0 {
            self.message.clear();
        }
        self.message.push(byte);
        let length = match self.message.first() {
            Some(0xFD) => 4, // init
            Some(0xFC) => 5, // one button
            Some(0xFA) => 7, // two buttons at once
            Some(0xFB) => 6, // expression pedal (EXP-1)
            // Not in a message: a byte lost, or a collision on the wire
            _ => {
                self.message.clear();
                return (false, Vec::new());
            }
        };
        if self.message.len() < length {
            return (false, Vec::new());
        }
        let message = std::mem::take(&mut self.message);
        let [command, payload @ .., checksum] = message.as_slice() else {
            return (false, Vec::new());
        };
        if payload.iter().fold(0, |sum, b| sum ^ b) != *checksum {
            return (false, Vec::new());
        }
        let mut edges = Vec::new();
        match command {
            // Plugged in again: every button is up
            0xFD => self.down = [false; BUTTONS],
            // After the pedal's id, pairs of (0x7D pressed / 0x7F released,
            // 0x7F - button)
            0xFC | 0xFA => {
                let (pairs, _) = payload.get(1..).unwrap_or_default().as_chunks::<2>();
                for &[kind, id] in pairs {
                    let button = usize::from(0x7F - id.min(0x7F));
                    let down = kind == 0x7D;
                    if let Some(state) = self.down.get_mut(button) {
                        if *state != down && (down || kind == 0x7F) {
                            *state = down;
                            edges.push(Edge { button, down });
                        }
                    }
                }
            }
            _ => {}
        }
        (true, edges)
    }
}

/// Opens the serial port raw, 8N1 at 31250 baud
fn open(path: &str) -> Result<File> {
    let port = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY)
        .open(path)
        .with_context(|| format!("opening {path}"))?;
    let fd = port.as_raw_fd();
    // SAFETY: an all-zero termios2 is a valid value, filled in by TCGETS2
    let mut settings: libc::termios2 = unsafe { std::mem::zeroed() };
    // SAFETY: `fd` is open, and `settings` is the struct TCGETS2 writes
    if unsafe { libc::ioctl(fd, libc::TCGETS2, &mut settings) } != 0 {
        return Err(std::io::Error::last_os_error()).context("reading the port settings");
    }
    settings.c_iflag = 0;
    settings.c_oflag = 0;
    settings.c_lflag = 0;
    // BOTHER: the baud rate is the number in c_ispeed / c_ospeed (31250 is
    // not one of the standard rates)
    settings.c_cflag = libc::BOTHER | libc::CS8 | libc::CREAD | libc::CLOCAL;
    settings.c_ispeed = BAUD;
    settings.c_ospeed = BAUD;
    settings.c_cc[libc::VMIN] = 1;
    settings.c_cc[libc::VTIME] = 0;
    // SAFETY: `fd` is open, and `settings` is the struct TCSETS2 reads
    if unsafe { libc::ioctl(fd, libc::TCSETS2, &settings) } != 0 {
        return Err(std::io::Error::last_os_error()).context("setting 31250 baud");
    }
    low_latency(fd);
    Ok(port)
}

/// Asks the adapter to hand bytes over at once: an FTDI chip keeps them up
/// to 16 ms otherwise, and the pedal sends its message again before the ACK
fn low_latency(fd: libc::c_int) {
    const ASYNC_LOW_LATENCY: libc::c_int = 1 << 13;
    // The kernel's `struct serial_struct` (72 bytes; libc has no binding):
    // `flags` is its fifth int
    let mut serial = [0 as libc::c_int; 32];
    // SAFETY: `fd` is open, and the buffer is larger than serial_struct
    let got = unsafe { libc::ioctl(fd, libc::TIOCGSERIAL, serial.as_mut_ptr()) } == 0;
    if let (true, Some(flags)) = (got, serial.get_mut(4)) {
        *flags |= ASYNC_LOW_LATENCY;
        // SAFETY: as above, the struct as TIOCGSERIAL filled it
        if unsafe { libc::ioctl(fd, libc::TIOCSSERIAL, serial.as_ptr()) } == 0 {
            return;
        }
    }
    eprintln!("ms4: low latency not set on the adapter, buttons may repeat");
}

fn main() -> Result<()> {
    let path = std::env::args().nth(1).unwrap_or_else(|| PORT.to_string());
    let mut port = open(&path)?;
    let mut midi = MidiOutput::new("MS-4")
        .map_err(|e| anyhow!("MIDI: {e}"))?
        .create_virtual("MS-4 Footswitch")
        .map_err(|e| anyhow!("MIDI port: {e}"))?;
    eprintln!(
        "ms4: {path} -> MIDI port \"MS-4 Footswitch\", CC {FIRST_CC}-{}",
        FIRST_CC + 3
    );

    let mut decoder = Decoder::default();
    // Our ACK comes back on the shared wire
    let mut echo = false;
    let mut buffer = [0u8; 64];
    loop {
        let read = port.read(&mut buffer).context("reading the pedal")?;
        if read == 0 {
            return Err(anyhow!("{path} closed"));
        }
        for &byte in buffer.get(..read).unwrap_or_default() {
            if std::mem::take(&mut echo) && byte == ACK {
                continue;
            }
            let (whole, edges) = decoder.push(byte);
            if whole {
                port.write_all(&[ACK]).context("answering the pedal")?;
                echo = true;
            }
            for Edge { button, down } in edges {
                eprintln!(
                    "ms4: button {} {}",
                    button + 1,
                    if down { "down" } else { "up" }
                );
                // Control change on channel 1; button < 4
                let cc = FIRST_CC + button as u8;
                midi.send(&[0xB0, cc, if down { 127 } else { 0 }])
                    .map_err(|e| anyhow!("MIDI send: {e}"))?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(decoder: &mut Decoder, bytes: &[u8]) -> (usize, Vec<Edge>) {
        let mut acks = 0;
        let mut edges = Vec::new();
        for &byte in bytes {
            let (whole, new) = decoder.push(byte);
            acks += usize::from(whole);
            edges.extend(new);
        }
        (acks, edges)
    }

    #[test]
    fn buttons_give_edges_and_every_message_an_ack() {
        let mut decoder = Decoder::default();
        // Init, button 1 down then up, button 4 down (as logged from a pedal)
        let (acks, edges) = feed(
            &mut decoder,
            &[
                0xFD, 0x08, 0x03, 0x0B, 0xFC, 0x08, 0x7D, 0x7F, 0x0A, 0xFC, 0x08, 0x7F, 0x7F, 0x08,
                0xFC, 0x08, 0x7D, 0x7C, 0x09,
            ],
        );
        assert_eq!(acks, 4);
        assert_eq!(
            edges,
            [
                Edge {
                    button: 0,
                    down: true
                },
                Edge {
                    button: 0,
                    down: false
                },
                Edge {
                    button: 3,
                    down: true
                },
            ]
        );
    }

    #[test]
    fn a_message_sent_again_is_one_press() {
        let mut decoder = Decoder::default();
        let press = [0xFC, 0x08, 0x7D, 0x7E, 0x0B];
        let (_, first) = feed(&mut decoder, &press);
        let (acks, again) = feed(&mut decoder, &press);
        assert_eq!(
            first,
            [Edge {
                button: 1,
                down: true
            }]
        );
        assert_eq!((acks, again), (1, vec![]));
    }

    #[test]
    fn a_bad_checksum_or_stray_bytes_are_dropped() {
        let mut decoder = Decoder::default();
        // Seen on the wire when both ends sent at once
        let (acks, edges) = feed(
            &mut decoder,
            &[0x08, 0x7F, 0xFC, 0x08, 0x7F, 0x7E, 0x10, 0xFF],
        );
        assert_eq!((acks, edges), (0, vec![]));
    }

    #[test]
    fn two_buttons_at_once() {
        let mut decoder = Decoder::default();
        decoder.down = [false, false, true, true];
        // Buttons 4 and 3 released (the protocol description's example)
        let (acks, edges) = feed(&mut decoder, &[0xFA, 0x08, 0x7F, 0x7C, 0x7F, 0x7D, 0x09]);
        assert_eq!(acks, 1);
        assert_eq!(
            edges,
            [
                Edge {
                    button: 3,
                    down: false
                },
                Edge {
                    button: 2,
                    down: false
                },
            ]
        );
    }
}
