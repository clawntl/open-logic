//! The command line of SD cards and eMMC.

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Sd {
    pub clk: usize,
    pub cmd: usize,
}

impl Default for Sd {
    fn default() -> Self {
        Self { clk: 0, cmd: 1 }
    }
}

const NAMES: &[(u64, &str)] = &[
    (0, "GO_IDLE_STATE"),
    (1, "SEND_OP_COND"),
    (2, "ALL_SEND_CID"),
    (3, "SEND_RELATIVE_ADDR"),
    (5, "IO_SEND_OP_COND"),
    (6, "SWITCH"),
    (7, "SELECT_CARD"),
    (8, "SEND_IF_COND"),
    (9, "SEND_CSD"),
    (10, "SEND_CID"),
    (11, "VOLTAGE_SWITCH"),
    (12, "STOP_TRANSMISSION"),
    (13, "SEND_STATUS"),
    (16, "SET_BLOCKLEN"),
    (17, "READ_SINGLE_BLOCK"),
    (18, "READ_MULTIPLE_BLOCK"),
    (19, "SEND_TUNING_BLOCK"),
    (23, "SET_BLOCK_COUNT"),
    (24, "WRITE_BLOCK"),
    (25, "WRITE_MULTIPLE_BLOCK"),
    (32, "ERASE_WR_BLK_START"),
    (33, "ERASE_WR_BLK_END"),
    (38, "ERASE"),
    (42, "LOCK_UNLOCK"),
    (52, "IO_RW_DIRECT"),
    (53, "IO_RW_EXTENDED"),
    (55, "APP_CMD"),
    (56, "GEN_CMD"),
];
const APP: &[(u64, &str)] = &[(6, "SET_BUS_WIDTH"), (13, "SD_STATUS"), (22, "SEND_NUM_WR_BLOCKS"), (23, "SET_WR_BLK_ERASE_COUNT"), (41, "SD_SEND_OP_COND"), (42, "SET_CLR_CARD_DETECT"), (51, "SEND_SCR")];

impl Decoder for Sd {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Clock", &mut self.clk);
        f.channel("CMD", &mut self.cmd);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.clk, self.cmd])?;
        distinct(&[self.clk, self.cmd])?;
        let mut pos = s.start();
        let mut last = 255;
        // the last command was APP_CMD; its answer comes between
        let mut app = false;
        loop {
            let mut bits: Vec<(u64, bool)> = Vec::new();
            let mut want = 48;
            while bits.len() < want {
                pos = s.edge_to(self.clk, pos, true)?;
                let b = s.level_before(self.cmd, pos)?;
                if bits.is_empty() && b {
                    continue;
                }
                bits.push((pos, b));
                if bits.len() == 2 && !b && matches!(last, 2 | 9 | 10) {
                    want = 136;
                }
            }
            let n = bits.len();
            let v = |a: usize, n: usize| bits[a..a + n].iter().fold(0u64, |v, b| v << 1 | b.1 as u64);
            let end = bits[n - 1].0 + (bits[n - 1].0 - bits[n - 2].0);
            let at = |a: usize, k: usize, kind| frame(self.cmd, bits[a].0, bits.get(a + k).map(|x| x.0).unwrap_or(end), kind);
            let values: Vec<bool> = bits.iter().map(|b| b.1).collect();
            let host = values[1];
            let index = v(2, 6);
            let crc_ok = v(n - 8, 7) as u32 == crc(&values[if n == 136 { 8 } else { 0 }..n - 8], 9, 7, 0);
            let mut crc_name = "CRC ";
            if host {
                let name = name_of(index, APP).filter(|_| app).or(name_of(index, NAMES));
                let a = if app && index != 55 { "ACMD" } else { "CMD" };
                s.put(at(0, 8, "command").value(index).text(format!("{a}{index} {}", name.unwrap_or("")).trim_end().into()))?;
                s.put(at(8, 32, "argument").num(v(8, 32), 32).number())?;
                (last, app) = (index, index == 55);
            } else if n == 136 {
                s.put(at(0, 8, "response").value(index).word("Response R2"))?;
                s.put(at(8, 120, "register").text(format!("0x{:014X}{:016X}", v(8, 56), v(64, 64))))?;
                last = 255;
            } else {
                // R3 has neither index nor CRC
                let r3 = index == 63 && v(n - 8, 7) == 127;
                s.put(at(0, 8, "response").value(index).text(if r3 { "Response R3".into() } else { format!("Response {index}") }))?;
                s.put(at(8, 32, "status").num(v(8, 32), 32).number())?;
                if r3 {
                    crc_name = "No CRC ";
                }
                last = 255;
            }
            let ok = crc_ok || crc_name == "No CRC ";
            s.put(at(n - 8, 7, "crc").num(v(n - 8, 7), 7).number().before(crc_name).check(ok))?;
            if !values[n - 1] {
                s.put(at(n - 1, 1, "error").word("No end bit").error())?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn commands() {
        // examples in the SD specification: CMD0 0x4A, CMD17 0x2A, response to CMD17 0x33
        let mut w = Wave::new(8e6, 2);
        w.us(2.0);
        let mut send = |v: u64, n: u32| {
            for b in std::iter::repeat_n(true, 8).chain(msb(v, n)).chain([true; 8]) {
                w.set(1, b).us(0.5).set(0, true).us(0.5).set(0, false);
            }
        };
        send(0x40 << 40 | 0x4A << 1 | 1, 48);
        send(0x51 << 40 | 0x2A << 1 | 1, 48);
        send(0x11 << 40 | 0x900 << 8 | 0x33 << 1 | 1, 48);
        send(0x77 << 40 | 0x32 << 1 | 1, 48);
        send(0x69 << 40 | 0x72 << 1 | 1, 48);
        send(0x3F << 40 | 0x80FF_8000 << 8 | 0xFF, 48);
        let t = said(&Sd::default(), &w);
        assert!(t.starts_with("CMD0 GO_IDLE_STATE, 0x00000000, CRC 0x4A, CMD17 READ_SINGLE_BLOCK, 0x00000000, CRC 0x2A, Response 17, 0x00000900, CRC 0x33, CMD55 APP_CMD, 0x00000000, CRC 0x32, ACMD41 SD_SEND_OP_COND, 0x00000000, CRC 0x72, Response R3, 0x80FF8000, No CRC 0x7F"), "{t}");
    }
}
