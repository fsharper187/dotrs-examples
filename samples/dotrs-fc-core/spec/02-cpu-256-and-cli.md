# dotrs-fc-core 技術仕様書 02: Ricoh 2A03 全 256 オペコード・トレース・CLI・E2E 検証仕様

## 1. Ricoh 2A03（MOS 6502 非 BCD）CPU アーキテクチャ（`src/cpu.rs` / `src/cpu_alu.rs`）

### 1-1. リセット・割り込み・スタックフラグ規則

1. **電源投入リセット（`Cpu::power_on`）と開始番地上書き（`Cpu::set_pc`）**
   - `power_on(&mut bus)`：`A = 0x00`, `X = 0x00`, `Y = 0x00`, `SP = 0xFD`, `P = 0x24`（`I = 1, U = 1`）, `cycles = 7`, `PC = bus.read_u16(CpuAddr::RESET_VECTOR)`（`$FFFC` 下位・`$FFFD` 上位のリトルエンディアン）。`bus` 側にも初期 `7` サイクル経過を通知する。
   - `soft_reset(&mut bus)`：`A, X, Y` を保持し、`SP = SP.wrapping_sub(3)`, `P.set_interrupt_disable(true)`, `PC = bus.read_u16(CpuAddr::RESET_VECTOR)`, `cycles += 7`。
   - `--pc <HEX>` 指定時（`nestest` 自動実行互換モード）：`power_on` 完了直後に `set_pc` で `PC` のみを上書きする（初期 `A=00 X=00 Y=00 P=24 SP=FD CYC=7` を維持）。
2. **スタック操作と `B` / `U` フラグビット規則**
   - スタック領域は常にページ 1（`$0100 | (SP as u16)`）に固定され、`SP` の加減算は `u8::wrapping_sub(1)` / `wrapping_add(1)` でページ 1 内を折り返す（`$0100` からプッシュで `$01FF` へ折り返し、ページ 0 やページ 2 へは絶対にはみ出さない）。
   - スタックへ `P` をプッシュする際のバイト値：
     - `PHP` および `BRK`：`(P.raw() | 0x30)`（bit 5 `U = 1`, bit 4 `B = 1`）
     - `NMI` および `IRQ`：`((P.raw() & !0x10) | 0x20)`（bit 5 `U = 1`, bit 4 `B = 0`）
   - スタックから `P` をポップする際（`PLP` および `RTI`）：
     - レジスタ格納値を `((pulled & !0x10) | 0x20)` に正規化する（実レジスタ上は常に `U = 1, B = 0`）。
3. **割り込み優先順位とサイクル**
   - 各 `step(&mut bus)` の冒頭で割り込みを検査する。`CpuRunState::Halted` の場合は実行せず即座に返る。
   - **NMI（マスク不能割り込み・最優先）**：`bus.poll_nmi()` が `true` の場合、現在 `PC`（上位→下位）と `(P & !0x10) | 0x20` をプッシュし、`I = 1` をセットして `PC = bus.read_u16(CpuAddr::NMI_VECTOR)`（`$FFFA/$FFFB`）へ遷移し、`7` サイクルを消費して 1 ステップ完了とする。
   - **IRQ（マスク可能割り込み）**：NMI がなく、`bus.irq_active()` が `true` かつ `P` の `I` フラグが `0` の場合、現在 `PC` と `(P & !0x10) | 0x20` をプッシュし、`I = 1` をセットして `PC = bus.read_u16(CpuAddr::IRQ_VECTOR)`（`$FFFE/$FFFF`）へ遷移し、`7` サイクルを消費する。
   - **`BRK` 命令（オペコード `0x00`）**：命令フェッチ後に `PC + 2`（オペコード直後のパディング 1 バイトを飛ばした復帰番地）を上位→下位の順でプッシュし、`P | 0x30`（`B = 1, U = 1`）をプッシュし、`I = 1` をセットして `PC = bus.read_u16(CpuAddr::IRQ_VECTOR)`（`$FFFE/$FFFF`）へ遷移する（`7` サイクル）。
4. **RP2A03 固有の BCD 無効演算**
   - `SED`（`0xF8`）・`CLD`（`0xD8`）・`PLP`・`RTI` によって `D` フラグ自体の `0/1` 状態は正しく保持・入出力されるが、`ADC` / `SBC`（および非公式 `*RRA` / `*ISB` / `*SBC`）の算術演算では **`D` フラグを一切参照せず常に純 2 進加減算**を行う：
     - `ADC(val)`：`sum16 = (A as u16) + (val as u16) + (C as u16)`、`res = sum16 as u8`、`C = sum16 > 0xFF`、`V = ((!(A ^ val) & (A ^ res)) & 0x80) != 0`、`A = res`、`N/Z` 更新。
     - `SBC(val)`：`ADC(val ^ 0xFF)` と完全に等価な 1 の補数加算で実装する（ボロー反転漏れや `V` フラグ不一致を構造的に排除）。

### 1-2. 全 13 アドレッシングモードと境界折り返し仕様

| モード | 命令長 | 実効アドレス解決と境界折り返し規則 |
| :--- | :---: | :--- |
| `Implied` | 1B | メモリオペランドなし |
| `Accumulator` | 1B | `A` レジスタ直接操作 |
| `Immediate` | 2B | `PC + 1` の即値 1 バイト |
| `ZeroPage` | 2B | `0x0000 \| (zp as u16)` |
| `ZeroPageX` | 2B | `0x0000 \| (zp.wrapping_add(X) as u16)`（※`$0100` へキャリーせず常にゼロページ内で折り返す） |
| `ZeroPageY` | 2B | `0x0000 \| (zp.wrapping_add(Y) as u16)`（※常にゼロページ内で折り返す） |
| `Relative` | 2B | `offset = imm as i8`、`next_pc = PC.wrapping_add(2)`、`target = next_pc.wrapping_add_signed(offset as i16)`。分岐成立時 `+1` サイクル、さらに `(next_pc & 0xFF00) != (target & 0xFF00)` なら追加 `+1`（計 `+2`）サイクル |
| `Absolute` | 3B | リトルエンディアン 16 ビット番地 `$nnnn` |
| `AbsoluteX` | 3B | `eff = base.wrapping_add(X as u16)`。ページ跨ぎ（`+p` 指定の読み取り命令のみ）で `+1` サイクル |
| `AbsoluteY` | 3B | `eff = base.wrapping_add(Y as u16)`。ページ跨ぎ（`+p` 指定の読み取り命令のみ）で `+1` サイクル |
| `Indirect` | 3B | `JMP ($nnnn)` 専用。下位バイトを `ptr` から読み、上位バイトを **`(ptr & 0xFF00) \| (ptr.wrapping_add(1) & 0x00FF)`** から読む（`JMP ($10FF)` は `$10FF` と `$1000` から読む NMOS 6502 仕様） |
| `IndexedIndirectX` | 2B | `($zp,X)`。`p = zp.wrapping_add(X)`、下位を `0x0000 \| p`、上位を **`0x0000 \| p.wrapping_add(1)`** から読む（`p == 0xFF` のとき `$00FF` と `$0000` から読むゼロページ折り返し必須） |
| `IndirectIndexedY` | 2B | `($zp),Y`。下位を `0x0000 \| zp`、上位を **`0x0000 \| zp.wrapping_add(1)`** から読んで `base` を構築し（`zp == 0xFF` は `$00FF` と `$0000`）、`eff = base.wrapping_add(Y as u16)`。`+p` 指定命令でページ跨ぎ時 `+1` サイクル |

- `JSR $nnnn`：3 バイト目のフェッチ位置（**`next_pc - 1` ＝ `PC + 2`**）を上位→下位の順でスタックへプッシュし、`PC = $nnnn` とする。`RTS` はスタックから下位→上位の順でポップした 16 ビット値に **`+ 1`** して `PC` とする。

---

## 2. 全 256 オペコード完全定義表（`src/opcode.rs`）

`0x00..=0xFF` の全 256 オペコードを配列添字を使わない `match` で定義する。
- **800 行上限対策の実装指針**：`src/opcode.rs` で `cargo fmt` 適用後に 1 アームが複数行へ折り返されて行数が膨張しないよう、短い `const fn` ヘルパー（例：`o(Brk, Imp, 7)` = 公式、`op(Ora, IndY, 5)` = 公式ページ跨ぎ `+1`、`ob(Bpl, 2)` = 公式分岐、`u(Slo, IndX, 8)` = 非公式、`up(Lax, IndY, 5)` = 非公式ページ跨ぎ `+1`）を定義して 1 アーム 1 行に収め、ファイル全体を 450 行以下に保つこと。

### 2-1. 16×16 オペコードマトリクス（`*` 付きは非公式オペコード、`+p` はページ跨ぎ `+1`、`+b` は分岐 `+1/+2`）

- **`0x00..=0x0F`**：
  `00`: `BRK` Imp(7) / `01`: `ORA` IndX(6) / `02`: `*JAM` Imp(2) / `03`: `*SLO` IndX(8) / `04`: `*NOP` Zp(3) / `05`: `ORA` Zp(3) / `06`: `ASL` Zp(5) / `07`: `*SLO` Zp(5) / `08`: `PHP` Imp(3) / `09`: `ORA` Imm(2) / `0A`: `ASL` Acc(2) / `0B`: `*ANC` Imm(2) / `0C`: `*NOP` Abs(4) / `0D`: `ORA` Abs(4) / `0E`: `ASL` Abs(6) / `0F`: `*SLO` Abs(6)
- **`0x10..=0x1F`**：
  `10`: `BPL` Rel(2+b) / `11`: `ORA` IndY(5+p) / `12`: `*JAM` Imp(2) / `13`: `*SLO` IndY(8) / `14`: `*NOP` ZpX(4) / `15`: `ORA` ZpX(4) / `16`: `ASL` ZpX(6) / `17`: `*SLO` ZpX(6) / `18`: `CLC` Imp(2) / `19`: `ORA` AbsY(4+p) / `1A`: `*NOP` Imp(2) / `1B`: `*SLO` AbsY(7) / `1C`: `*NOP` AbsX(4+p) / `1D`: `ORA` AbsX(4+p) / `1E`: `ASL` AbsX(7) / `1F`: `*SLO` AbsX(7)
- **`0x20..=0x2F`**：
  `20`: `JSR` Abs(6) / `21`: `AND` IndX(6) / `22`: `*JAM` Imp(2) / `23`: `*RLA` IndX(8) / `24`: `BIT` Zp(3) / `25`: `AND` Zp(3) / `26`: `ROL` Zp(5) / `27`: `*RLA` Zp(5) / `28`: `PLP` Imp(4) / `29`: `AND` Imm(2) / `2A`: `ROL` Acc(2) / `2B`: `*ANC` Imm(2) / `2C`: `BIT` Abs(4) / `2D`: `AND` Abs(4) / `2E`: `ROL` Abs(6) / `2F`: `*RLA` Abs(6)
- **`0x30..=0x3F`**：
  `30`: `BMI` Rel(2+b) / `31`: `AND` IndY(5+p) / `32`: `*JAM` Imp(2) / `33`: `*RLA` IndY(8) / `34`: `*NOP` ZpX(4) / `35`: `AND` ZpX(4) / `36`: `ROL` ZpX(6) / `37`: `*RLA` ZpX(6) / `38`: `SEC` Imp(2) / `39`: `AND` AbsY(4+p) / `3A`: `*NOP` Imp(2) / `3B`: `*RLA` AbsY(7) / `3C`: `*NOP` AbsX(4+p) / `3D`: `AND` AbsX(4+p) / `3E`: `ROL` AbsX(7) / `3F`: `*RLA` AbsX(7)
- **`0x40..=0x4F`**：
  `40`: `RTI` Imp(6) / `41`: `EOR` IndX(6) / `42`: `*JAM` Imp(2) / `43`: `*SRE` IndX(8) / `44`: `*NOP` Zp(3) / `45`: `EOR` Zp(3) / `46`: `LSR` Zp(5) / `47`: `*SRE` Zp(5) / `48`: `PHA` Imp(3) / `49`: `EOR` Imm(2) / `4A`: `LSR` Acc(2) / `4B`: `*ALR` Imm(2) / `4C`: `JMP` Abs(3) / `4D`: `EOR` Abs(4) / `4E`: `LSR` Abs(6) / `4F`: `*SRE` Abs(6)
- **`0x50..=0x5F`**：
  `50`: `BVC` Rel(2+b) / `51`: `EOR` IndY(5+p) / `52`: `*JAM` Imp(2) / `53`: `*SRE` IndY(8) / `54`: `*NOP` ZpX(4) / `55`: `EOR` ZpX(4) / `56`: `LSR` ZpX(6) / `57`: `*SRE` ZpX(6) / `58`: `CLI` Imp(2) / `59`: `EOR` AbsY(4+p) / `5A`: `*NOP` Imp(2) / `5B`: `*SRE` AbsY(7) / `5C`: `*NOP` AbsX(4+p) / `5D`: `EOR` AbsX(4+p) / `5E`: `LSR` AbsX(7) / `5F`: `*SRE` AbsX(7)
- **`0x60..=0x6F`**：
  `60`: `RTS` Imp(6) / `61`: `ADC` IndX(6) / `62`: `*JAM` Imp(2) / `63`: `*RRA` IndX(8) / `64`: `*NOP` Zp(3) / `65`: `ADC` Zp(3) / `66`: `ROR` Zp(5) / `67`: `*RRA` Zp(5) / `68`: `PLA` Imp(4) / `69`: `ADC` Imm(2) / `6A`: `ROR` Acc(2) / `6B`: `*ARR` Imm(2) / `6C`: `JMP` Ind(5) / `6D`: `ADC` Abs(4) / `6E`: `ROR` Abs(6) / `6F`: `*RRA` Abs(6)
- **`0x70..=0x7F`**：
  `70`: `BVS` Rel(2+b) / `71`: `ADC` IndY(5+p) / `72`: `*JAM` Imp(2) / `73`: `*RRA` IndY(8) / `74`: `*NOP` ZpX(4) / `75`: `ADC` ZpX(4) / `76`: `ROR` ZpX(6) / `77`: `*RRA` ZpX(6) / `78`: `SEI` Imp(2) / `79`: `ADC` AbsY(4+p) / `7A`: `*NOP` Imp(2) / `7B`: `*RRA` AbsY(7) / `7C`: `*NOP` AbsX(4+p) / `7D`: `ADC` AbsX(4+p) / `7E`: `ROR` AbsX(7) / `7F`: `*RRA` AbsX(7)
- **`0x80..=0x8F`**：
  `80`: `*NOP` Imm(2) / `81`: `STA` IndX(6) / `82`: `*NOP` Imm(2) / `83`: `*SAX` IndX(6) / `84`: `STY` Zp(3) / `85`: `STA` Zp(3) / `86`: `STX` Zp(3) / `87`: `*SAX` Zp(3) / `88`: `DEY` Imp(2) / `89`: `*NOP` Imm(2) / `8A`: `TXA` Imp(2) / `8B`: `*XAA` Imm(2) / `8C`: `STY` Abs(4) / `8D`: `STA` Abs(4) / `8E`: `STX` Abs(4) / `8F`: `*SAX` Abs(4)
- **`0x90..=0x9F`**：
  `90`: `BCC` Rel(2+b) / `91`: `STA` IndY(6) / `92`: `*JAM` Imp(2) / `93`: `*SHA` IndY(6) / `94`: `STY` ZpX(4) / `95`: `STA` ZpX(4) / `96`: `STX` ZpY(4) / `97`: `*SAX` ZpY(4) / `98`: `TYA` Imp(2) / `99`: `STA` AbsY(5) / `9A`: `TXS` Imp(2) / `9B`: `*TAS` AbsY(5) / `9C`: `*SHY` AbsX(5) / `9D`: `STA` AbsX(5) / `9E`: `*SHX` AbsY(5) / `9F`: `*SHA` AbsY(5)
- **`0xA0..=0xAF`**：
  `A0`: `LDY` Imm(2) / `A1`: `LDA` IndX(6) / `A2`: `LDX` Imm(2) / `A3`: `*LAX` IndX(6) / `A4`: `LDY` Zp(3) / `A5`: `LDA` Zp(3) / `A6`: `LDX` Zp(3) / `A7`: `*LAX` Zp(3) / `A8`: `TAY` Imp(2) / `A9`: `LDA` Imm(2) / `AA`: `TAX` Imp(2) / `AB`: `*LAX` Imm(2) / `AC`: `LDY` Abs(4) / `AD`: `LDA` Abs(4) / `AE`: `LDX` Abs(4) / `AF`: `*LAX` Abs(4)
- **`0xB0..=0xBF`**：
  `B0`: `BCS` Rel(2+b) / `B1`: `LDA` IndY(5+p) / `B2`: `*JAM` Imp(2) / `B3`: `*LAX` IndY(5+p) / `B4`: `LDY` ZpX(4) / `B5`: `LDA` ZpX(4) / `B6`: `LDX` ZpY(4) / `B7`: `*LAX` ZpY(4) / `B8`: `CLV` Imp(2) / `B9`: `LDA` AbsY(4+p) / `BA`: `TSX` Imp(2) / `BB`: `*LAS` AbsY(4+p) / `BC`: `LDY` AbsX(4+p) / `BD`: `LDA` AbsX(4+p) / `BE`: `LDX` AbsY(4+p) / `BF`: `*LAX` AbsY(4+p)
- **`0xC0..=0xCF`**：
  `C0`: `CPY` Imm(2) / `C1`: `CMP` IndX(6) / `C2`: `*NOP` Imm(2) / `C3`: `*DCP` IndX(8) / `C4`: `CPY` Zp(3) / `C5`: `CMP` Zp(3) / `C6`: `DEC` Zp(5) / `C7`: `*DCP` Zp(5) / `C8`: `INY` Imp(2) / `C9`: `CMP` Imm(2) / `CA`: `DEX` Imp(2) / `CB`: `*AXS` Imm(2) / `CC`: `CPY` Abs(4) / `CD`: `CMP` Abs(4) / `CE`: `DEC` Abs(6) / `CF`: `*DCP` Abs(6)
- **`0xD0..=0xDF`**：
  `D0`: `BNE` Rel(2+b) / `D1`: `CMP` IndY(5+p) / `D2`: `*JAM` Imp(2) / `D3`: `*DCP` IndY(8) / `D4`: `*NOP` ZpX(4) / `D5`: `CMP` ZpX(4) / `D6`: `DEC` ZpX(6) / `D7`: `*DCP` ZpX(6) / `D8`: `CLD` Imp(2) / `D9`: `CMP` AbsY(4+p) / `DA`: `*NOP` Imp(2) / `DB`: `*DCP` AbsY(7) / `DC`: `*NOP` AbsX(4+p) / `DD`: `CMP` AbsX(4+p) / `DE`: `DEC` AbsX(7) / `DF`: `*DCP` AbsX(7)
- **`0xE0..=0xEF`**：
  `E0`: `CPX` Imm(2) / `E1`: `SBC` IndX(6) / `E2`: `*NOP` Imm(2) / `E3`: `*ISB` IndX(8) / `E4`: `CPX` Zp(3) / `E5`: `SBC` Zp(3) / `E6`: `INC` Zp(5) / `E7`: `*ISB` Zp(5) / `E8`: `INX` Imp(2) / `E9`: `SBC` Imm(2) / `EA`: `NOP` Imp(2) / `EB`: `*SBC` Imm(2) / `EC`: `CPX` Abs(4) / `ED`: `SBC` Abs(4) / `EE`: `INC` Abs(6) / `EF`: `*ISB` Abs(6)
- **`0xF0..=0xFF`**：
  `F0`: `BEQ` Rel(2+b) / `F1`: `SBC` IndY(5+p) / `F2`: `*JAM` Imp(2) / `F3`: `*ISB` IndY(8) / `F4`: `*NOP` ZpX(4) / `F5`: `SBC` ZpX(4) / `F6`: `INC` ZpX(6) / `F7`: `*ISB` ZpX(6) / `F8`: `SED` Imp(2) / `F9`: `SBC` AbsY(4+p) / `FA`: `*NOP` Imp(2) / `FB`: `*ISB` AbsY(7) / `FC`: `*NOP` AbsX(4+p) / `FD`: `SBC` AbsX(4+p) / `FE`: `INC` AbsX(7) / `FF`: `*ISB` AbsX(7)

### 2-2. 非公式オペコードの厳密セマンティクス

1. **`*NOP`（多重 NOP 27 種）**：実効アドレスの解決（`+p` 指定の `AbsX` でのページ跨ぎ `+1` サイクルおよび読み取りバスアクセスを含む）のみを行い、レジスタとフラグを変更しない。
2. **`*LAX`**：メモリ（または `#imm` `0xAB`）から値 `v` を読み、`A = v; X = v` とし、`N/Z` を更新する。
3. **`*SAX`**：`A & X` を実効アドレスへ書き込む（フラグ変更なし）。
4. **`*SBC`（`0xEB`）**：公式 `SBC #imm`（`0xE9`）と同一の減算・フラグ更新を行う。
5. **`*DCP`**：実効アドレスの値を `v = m.wrapping_sub(1)` としてメモリへ書き戻し、`CMP(v)`（`A` と `v` の比較による `C/Z/N` 更新、`A` は不変）を実行する。
6. **`*ISB`（別名 `ISC`）**：実効アドレスの値を `v = m.wrapping_add(1)` としてメモリへ書き戻し、`SBC(v)` を実行する。
7. **`*SLO`**：実効アドレスの値を左 1 ビット算術シフト（`C = (m >> 7) != 0`, `v = m << 1`）してメモリへ書き戻し、`A |= v`、`N/Z` 更新。
8. **`*RLA`**：実効アドレスの値をキャリー付き左回転（`old_c = C as u8`, `C = (m >> 7) != 0`, `v = (m << 1) | old_c`）してメモリへ書き戻し、`A &= v`、`N/Z` 更新。
9. **`*SRE`**：実効アドレスの値を右 1 ビット論理シフト（`C = (m & 1) != 0`, `v = m >> 1`）してメモリへ書き戻し、`A ^= v`、`N/Z` 更新。
10. **`*RRA`**：実効アドレスの値をキャリー付き右回転（`old_c = C as u8`, `C = (m & 1) != 0`, `v = (m >> 1) | (old_c << 7)`）してメモリへ書き戻し、`ADC(v)` を実行する。
11. **`*ANC`（`0x0B`, `0x2B`）**：`A &= imm`、`N/Z` 更新、`C = (A & 0x80) != 0`。
12. **`*ALR`（`0x4B`）**：`t = A & imm`、`C = (t & 1) != 0`、`A = t >> 1`、`N/Z` 更新。
13. **`*ARR`（`0x6B`）**：`t = A & imm`、`A = (t >> 1) | ((C as u8) << 7)`、`N/Z` 更新、`C = ((A >> 6) & 1) != 0`、`V = (((A >> 6) ^ (A >> 5)) & 1) != 0`。
14. **`*AXS`（別名 `SBX`, `0xCB`）**：`t = A & X`、`(diff, borrow) = t.overflowing_sub(imm)`、`X = diff`、`C = !borrow`、`X` に基づき `N/Z` 更新（`V` は変更しない）。
15. **`*XAA`（`0x8B`）**：決定論的定義として `A = X & imm`、`N/Z` 更新。
16. **`*LAS`（`0xBB`）**：`v = m & SP`、`A = v; X = v; SP = v`、`N/Z` 更新。
17. **上位アドレスマスクストア系（`*SHA` `0x93`/`0x9F`、`*SHX` `0x9E`、`*SHY` `0x9C`、`*TAS` `0x9B`）**：
    - インデックス加算前のベースアドレスを `base`（上位バイト `base_hi = (base >> 8) as u8`）、実効アドレスを `eff` とする。
    - ソースマスク値 `src` は `*SHA` で `A & X`、`*SHX` で `X`、`*SHY` で `Y`、`*TAS` で `SP = A & X; SP` とする。
    - `masked = src & (base_hi.wrapping_add(1))`。ページ跨ぎが発生した場合（`(base & 0xFF00) != (eff & 0xFF00)`）は書き込み先アドレスも `((masked as u16) << 8) | (eff & 0x00FF)` となり、ページ跨ぎがない場合は `eff` へ `masked` を書き込む（フラグ変更なし）。
18. **`*JAM`（別名 `KIL`, 全 12 種）**：命令フェッチで `2` サイクル消費し、`PC` はその `JAM` 命令の番地を指したまま `CpuRunState::Halted { opcode, pc }` に遷移する（パニックや無限ハングは起こさない）。

---

## 3. 非破壊逆アセンブラと `nestest` 互換トレース形式（`src/trace.rs`）

- 逆アセンブルおよび実行前トレース行の生成は、必ず `SystemBus::peek`（ハードウェア状態を変化させない非破壊参照）のみを用いて行う。
- 公式命令は先頭空白＋3 文字ニーモニック（例：` LDA`）、非公式命令は `*`＋3 文字ニーモニック（例：`*LAX`, `*NOP`, `*ISB`）で整形する。
- **トレース 1 行出力フォーマット**（実行直前の `PC`・機械語 1〜3B・逆アセンブル文字列・実行前レジスタ `A, X, Y, P, SP`・累積サイクル `CYC`）：
  ```text
  C000  4C F5 C5  JMP $C5F5                       A:00 X:00 Y:00 P:24 SP:FD CYC:7
  C5F5  A2 00     LDX #$00                        A:00 X:00 Y:00 P:24 SP:FD CYC:10
  ```

---

## 4. CLI サブコマンド仕様（`src/cli.rs` / `src/main.rs`）

1. **ヘルプ表示**
   - `dotrs-fc-core --help`（または `-h` / `help`）：使用方法・サブコマンド一覧を標準出力へ表示し終了コード `0` で終了。引数なし起動時は簡潔な使用方法案内を標準エラーへ出力し非 `0` で終了。
2. **カートリッジ診断（`inspect`）**
   - `dotrs-fc-core inspect --rom <FILE>`
   - 出力キー：`format=<iNES1.0|NES2.0>`, `mapper=<ID>`, `mapper_supported=<true|false>`, `mirroring=<Horizontal|Vertical|FourScreen>`, `battery=<true|false>`, `trainer=<true|false>`, `prg_rom_bytes=<N>`, `chr_rom_bytes=<N>`, `chr_ram_bytes=<N>`, `prg_crc32=<HEX8>`, `vector_nmi=<HEX4>`, `vector_reset=<HEX4>`, `vector_irq=<HEX4>`（Mapper 0 時はベクタ実番地も出力）。
3. **非破壊逆アセンブル（`disasm`）**
   - `dotrs-fc-core disasm --rom <FILE> [--addr <HEX4>] [--count <1..4096>]`（`--addr` 省略時は `RESET` ベクタ先、`--count` 既定 `32`）
   - 指定番地から命令境界に沿って `--count` 命令分の `ADDR  BYTES     MNEMONIC OPERAND` 行を出力。
4. **決定論トレース実行（`trace`）**
   - `dotrs-fc-core trace --rom <FILE> [--pc <HEX4>] [--max-steps <1..5000000>] [--max-cycles <u64>] [--quiet] [--peek <HEX4[:LEN]>...]`
   - `--quiet` 未指定時は各ステップの `nestest` 互換トレース行を出力し、実行終了時に以下の最終サマリ行を出力する：
     - `stop_reason=<StepLimitReached|CycleLimitReached|Halted>`
     - `halted_opcode=<NONE|HEX2>`
     - `steps=<N>`
     - `cycles=<N>`
     - `final_pc=<HEX4>`, `final_a=<HEX2>`, `final_x=<HEX2>`, `final_y=<HEX2>`, `final_p=<HEX2>`, `final_sp=<HEX2>`
     - 各 `--peek <ADDR[:LEN]>`（`LEN` 省略時は `1`、上限 `256`）に対し `peek[<HEX4>:<LEN>]=<UPPER_HEX_BYTES>` を出力（例：`--peek 0002:2` → `peek[0002:2]=0000`）。
5. **内蔵総合セルフテスト（`selftest`）**
   - `dotrs-fc-core selftest`
   - `src/selftest.rs` 内の全テストスイート（① 256 オペコード網羅デコード検査、② 公式 ALU・`ADC`/`SBC` オーバーフローと BCD 無効検査、③ シフト・分岐ページ跨ぎサイクル検査、④ ゼロページ／スタック折り返し・間接 `JMP ($xxFF)`・WRAM 4 重ミラー検査、⑤ `BRK`/`IRQ`/`NMI` と `B`/`U` フラグ検査、⑥ `$4014` OAM DMA 偶奇サイクル検査、⑦ 非公式命令群と `*JAM` 安全停止検査）を実行し、各スイートの `PASS: <suite_name>` と末尾 `selftest=PASS total=<N>` を出力して終了コード `0` で終了する。

---

## 5. 同梱 E2E テスト仕様（`tests/main.rs`）

`harness = false`・`#![no_std]`・`#![no_main]`・`#![forbid(unsafe_code)]` で実装し、3 段バイナリパス解決（`DOTRS_FC_CORE_BIN` → `CARGO_BIN_EXE_dotrs-fc-core` → `current_exe()` 相対探索）と `TempDirectory` を用いて、機械語配列から動的構築した一時 `.nes` ファイルに対して実サブプロセス実行で以下の全 8 シナリオを検証する。

1. **CLI ヘルプと異常系・破損 ROM 防御**：`--help` の終了コード `0` 確認、未知フラグ・存在しないファイル・不正マジックバイト・切り詰め（サイズ不足）iNES ファイル・未対応マッパー番号（例：Mapper 99 での `trace`）がすべてパニックせず非 `0` 終了コードで安全に拒否されること。
2. **`selftest` サブコマンド完走**：`dotrs-fc-core selftest` が終了コード `0` で完走し、`selftest=PASS` が出力されること。
3. **`inspect` による NROM-128 / NROM-256 / NES 2.0 診断**：動的生成した NROM-128（16KB PRG ミラー + CHR-RAM）および NROM-256（32KB PRG + 8KB CHR-ROM + 512B Trainer）に対して `inspect` を実行し、サイズ・ミラーリング・トレーナー・3 ベクタ番地・CRC32 が正確に報告されること。
4. **`disasm` による公式・非公式命令逆アセンブル**：公式命令と非公式命令（`*LAX`, `*ISB`, `*NOP` 等）を混在させた動的 `.nes` に対して `disasm` を実行し、命令バイト列・オペランド表記・非公式 `*` 接頭辞が正確に出力されること。
5. **公式 ALU・2A03 BCD 無効・分岐ページ跨ぎサイクル精度 E2E**：`SED` 実行後の `ADC`/`SBC` が 10 進補正を行わず純 2 進結果と正確な `C/V/N/Z` フラグになること、およびページ境界を跨ぐ条件分岐（`+2` サイクル）と同一ページ分岐（`+1` サイクル）・不成立（`+0` サイクル）の累積 `cycles=` が理論値と一致すること。
6. **ハードウェア折り返し仕様と WRAM ミラー E2E**：間接 `JMP ($10FF)` が `$1100` ではなく `$10FF` と `$1000` から飛び先を読むこと、`($FF),Y` と `($FF,X)` がゼロページ内で折り返すこと、および `$0010` への書き込みがミラー先 `$0810` / `$1810`（`--peek` 確認）へ反映されること。
7. **`BRK` / `JSR` / `RTS` / `RTI` スタック割り込み遷移 E2E**：サブルーチン呼び出しと `BRK` 割り込みハンドラ（スタック上のプッシュされた `P` に `0x30` が立っていることをハンドラ内で検証して `$6000` へ結果を書き出し `RTI` で `BRK` の 2 バイト先へ復帰）を動的 `.nes` で実行し、`--peek 6000:4` で期待値一致を確認すること。
8. **非公式オペコード実行と `*JAM` 安全停止 E2E**：`*LAX`, `*SAX`, `*DCP`, `*ISB`, `*SLO`, `*RLA`, `*SRE`, `*RRA`, `*AXS`, 多重 `*NOP` を連続実行して計算結果を `$6000..` に書き出した後、末尾の `*JAM`（`0x02`）で `stop_reason=Halted` かつ `halted_opcode=02` として終了コード `0` で安全に停止すること。