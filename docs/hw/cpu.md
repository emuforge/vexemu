# MC68A09 CPU

The GCE Vectrex runs a Motorola **MC68A09** 8-bit microprocessor clocked at **1.5 MHz**
(6 MHz crystal divided by 4, giving a 666.67 ns E-clock period and 30,000 E-cycles per nominal
50 Hz refresh frame).

## Implementation (`crates/vex-m6809`)

`vex-m6809` is our own implementation of the MC6809 instruction set, written from the *Motorola
MC6809-MC6809E Microprocessor Programming Manual* (M6809PM) and *MC6809 Data Sheet*.

### Register set

| Register | Width | Role |
|---|---|---|
| `A`, `B` (`D`) | 8 + 8 (16) | Dual accumulators, concatenated as big-endian `D = (A << 8) \| B` |
| `X`, `Y` | 16 | Index registers |
| `U`, `S` | 16 | User stack pointer (`U`) and hardware stack pointer (`S`) |
| `PC` | 16 | Program counter |
| `DP` | 8 | Direct page high address byte (cleared to `$00` on reset; EXEC uses `$D0` for VIA and `$C8` for RAM) |
| `CC` | 8 | Condition codes (`E F H I N Z V C`) |

### Instruction coverage and timing

- **Opcode pages:** Page 1 (`$00..$FF`), Page 2 (`$10` prefix: long conditional branches, `SWI2`,
  `CMPD`, `CMPY`, `LDY`, `STY`, `LDS`, `STS`), and Page 3 (`$11` prefix: `SWI3`, `CMPU`, `CMPS`).
- **Addressing modes:** Inherent, immediate, direct (`(DP << 8) | lo`), extended, relative (8- and
  16-bit), and all indexed postbyte forms (5-bit signed offset, `,R+`, `,R++`, `,-R`, `,--R`, `,R`,
  `A,R`, `B,R`, `D,R`, `n8,R`, `n16,R`, `n8,PCR`, `n16,PCR`, and all indirect forms `[...]`).
- **Cycle accounting:** Every memory transfer calls `Bus::read` or `Bus::write` (1 E-cycle each),
  and internal micro-cycles call `Bus::idle(n)`. This gives single-E-cycle alignment for consecutive
  VIA writes such as `STD $D004` while allowing the Vectrex bus to skip peripheral work during ROM
  and RAM instructions.
- **Interrupts:** Edge-triggered `NMI` (inhibited after reset until the first load of `S`, per
  M6809PM), level-sensitive `FIRQ` (fast 3-byte stack frame with `E=0`) and `IRQ` (full 12-byte
  stack frame with `E=1`), software interrupts `SWI`/`SWI2`/`SWI3`, `CWAI`, `SYNC`, and `RTI`.
- **Hardware vectors (`$FFF2..$FFFF`):** `SWI3` (`$FFF2`), `SWI2` (`$FFF4`), `FIRQ` (`$FFF6`),
  `IRQ` (`$FFF8`), `SWI` (`$FFFA`), `NMI` (`$FFFC`), `RESET` (`$FFFE`).
- **Savestates:** Serialized via `forge-state` in section `6809` (version 1) inside `VEXM`
  ([Savestates](../savestates.md)).

## Sources and known simplifications

- **Sources:** Motorola *MC6809-MC6809E Microprocessor Programming Manual* (M6809PM) and *MC6809 /
  MC6809E Data Sheet*.
- **Simplifications:** Undocumented/unassigned opcode slots (such as `$01`, `$02`, `$14`, `$15`)
  are treated as short NOPs rather than undocumented hardware combinations; mixed 8-bit/16-bit
  `TFR`/`EXG` transfers extend 8-bit sources with `$FF` in the high byte.
