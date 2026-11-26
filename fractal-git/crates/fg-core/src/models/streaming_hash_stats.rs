//! Module: fg-core — Streaming Git Blob Text/Binary Census
//! File Path: crates/fg-core/src/models/streaming_hash_stats.rs
//! Architecture Role: Tracks line-ending and printability statistics across streamed 64 KiB
//!   chunks, mirroring Git's `gather_stats` and `convert_is_binary` predicates in `convert.c`.

/// Streaming line-ending and printability census matching Git's `gather_stats` in `convert.c`.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct StreamTextStats {
    nul: u64,
    lone_cr: u64,
    pub(super) crlf: u64,
    printable: u64,
    nonprintable: u64,
    prev_ended_cr: bool,
    last_byte: Option<u8>,
}

impl StreamTextStats {
    /// Feeds one streamed byte slice into the running text census.
    pub(super) fn feed(&mut self, chunk: &[u8]) {
        if chunk.is_empty() {
            return;
        }
        let mut idx = 0usize;
        if self.prev_ended_cr {
            self.prev_ended_cr = false;
            if chunk[0] == b'\n' {
                self.crlf += 1;
                idx = 1;
            } else {
                self.lone_cr += 1;
            }
        }
        while idx < chunk.len() {
            let byte = chunk[idx];
            idx += 1;
            match byte {
                b'\r' if idx < chunk.len() && chunk[idx] == b'\n' => {
                    self.crlf += 1;
                    idx += 1;
                }
                b'\r' if idx < chunk.len() => self.lone_cr += 1,
                b'\r' => self.prev_ended_cr = true,
                b'\n' => {}
                0x7f => self.nonprintable += 1,
                b'\x08' | b'\t' | 0x1b | 0x0c => self.printable += 1,
                _ if byte < 0x20 => {
                    self.nul += u64::from(byte == 0);
                    self.nonprintable += 1;
                }
                _ => self.printable += 1,
            }
        }
        self.last_byte = chunk.last().copied();
    }

    /// Finalizes trailing-CR and trailing DOS EOF (`0x1a`) adjustments at EOF.
    pub(super) fn finish(&mut self) {
        if self.prev_ended_cr {
            self.prev_ended_cr = false;
            self.lone_cr += 1;
        }
        if self.last_byte == Some(0x1a) && self.nonprintable > 0 {
            self.nonprintable -= 1;
        }
    }

    /// Applies Git's `convert_is_binary` predicate: bare CR, NUL, or excessive non-printable bytes.
    pub(super) fn looks_binary(&self) -> bool {
        self.lone_cr > 0 || self.nul > 0 || (self.printable >> 7) < self.nonprintable
    }
}
