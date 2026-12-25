use crate::domain::{ByteConst, CpuAddr, Registers, StatusFlags};

/// RP2A03 非 BCD の純 2 進加算（D フラグを一切参照しない）を実行します。
pub fn adc(regs: &mut Registers, val: u8) {
    let carry_in = if regs.p.carry() { 1u16 } else { 0u16 };
    let a = regs.a;
    let sum16 = (a as u16).wrapping_add(val as u16).wrapping_add(carry_in);
    let res = sum16 as u8;
    let overflow = ((!(a ^ val) & (a ^ res)) & ByteConst::SIGN_BIT) != 0;
    regs.p.set_carry(sum16 > ByteConst::MAX_U8);
    regs.p.set_overflow(overflow);
    regs.a = res;
    regs.p.update_nz(res);
}

/// RP2A03 非 BCD の 1 の補数減算（`ADC(val ^ 0xFF)` と等価）を実行します。
pub fn sbc(regs: &mut Registers, val: u8) {
    adc(regs, val ^ ByteConst::FULL_MASK);
}

pub fn ora(regs: &mut Registers, val: u8) {
    regs.a |= val;
    regs.p.update_nz(regs.a);
}

pub fn and(regs: &mut Registers, val: u8) {
    regs.a &= val;
    regs.p.update_nz(regs.a);
}

pub fn eor(regs: &mut Registers, val: u8) {
    regs.a ^= val;
    regs.p.update_nz(regs.a);
}

pub fn bit(regs: &mut Registers, val: u8) {
    regs.p.set_zero((regs.a & val) == 0);
    regs.p.set_overflow((val & StatusFlags::OVERFLOW) != 0);
    regs.p.set_negative((val & StatusFlags::NEGATIVE) != 0);
}

pub fn compare(regs: &mut Registers, lhs: u8, rhs: u8) {
    let diff = lhs.wrapping_sub(rhs);
    regs.p.set_carry(lhs >= rhs);
    regs.p.update_nz(diff);
}

pub fn asl_val(regs: &mut Registers, val: u8) -> u8 {
    regs.p.set_carry((val >> ByteConst::HIGH_SHIFT) != 0);
    let res = val << 1;
    regs.p.update_nz(res);
    res
}

pub fn lsr_val(regs: &mut Registers, val: u8) -> u8 {
    regs.p.set_carry((val & 1) != 0);
    let res = val >> 1;
    regs.p.update_nz(res);
    res
}

pub fn rol_val(regs: &mut Registers, val: u8) -> u8 {
    let old_c = if regs.p.carry() { 1u8 } else { 0u8 };
    regs.p.set_carry((val >> ByteConst::HIGH_SHIFT) != 0);
    let res = (val << 1) | old_c;
    regs.p.update_nz(res);
    res
}

pub fn ror_val(regs: &mut Registers, val: u8) -> u8 {
    let old_c = if regs.p.carry() { 1u8 } else { 0u8 };
    regs.p.set_carry((val & 1) != 0);
    let res = (val >> 1) | (old_c << ByteConst::HIGH_SHIFT);
    regs.p.update_nz(res);
    res
}

pub fn inc_val(regs: &mut Registers, val: u8) -> u8 {
    let res = val.wrapping_add(1);
    regs.p.update_nz(res);
    res
}

pub fn dec_val(regs: &mut Registers, val: u8) -> u8 {
    let res = val.wrapping_sub(1);
    regs.p.update_nz(res);
    res
}

/// 非公式 `*LAX`: `A = X = val` と `N/Z` 更新を行います。
pub fn lax(regs: &mut Registers, val: u8) {
    regs.a = val;
    regs.x = val;
    regs.p.update_nz(val);
}

/// 非公式 `*DCP`: `m - 1` を算出し、`CMP(m - 1)` を実行して書き戻し値を返します。
pub fn dcp(regs: &mut Registers, val: u8) -> u8 {
    let res = val.wrapping_sub(1);
    compare(regs, regs.a, res);
    res
}

/// 非公式 `*ISB`（別名 `ISC`）: `m + 1` を算出し、`SBC(m + 1)` を実行して書き戻し値を返します。
pub fn isb(regs: &mut Registers, val: u8) -> u8 {
    let res = val.wrapping_add(1);
    sbc(regs, res);
    res
}

/// 非公式 `*SLO`: `ASL` 後に `A |= res` を行います。
pub fn slo(regs: &mut Registers, val: u8) -> u8 {
    regs.p.set_carry((val >> ByteConst::HIGH_SHIFT) != 0);
    let res = val << 1;
    regs.a |= res;
    regs.p.update_nz(regs.a);
    res
}

/// 非公式 `*RLA`: `ROL` 後に `A &= res` を行います。
pub fn rla(regs: &mut Registers, val: u8) -> u8 {
    let old_c = if regs.p.carry() { 1u8 } else { 0u8 };
    regs.p.set_carry((val >> ByteConst::HIGH_SHIFT) != 0);
    let res = (val << 1) | old_c;
    regs.a &= res;
    regs.p.update_nz(regs.a);
    res
}

/// 非公式 `*SRE`: `LSR` 後に `A ^= res` を行います。
pub fn sre(regs: &mut Registers, val: u8) -> u8 {
    regs.p.set_carry((val & 1) != 0);
    let res = val >> 1;
    regs.a ^= res;
    regs.p.update_nz(regs.a);
    res
}

/// 非公式 `*RRA`: `ROR` 後に `ADC(res)` を行います。
pub fn rra(regs: &mut Registers, val: u8) -> u8 {
    let old_c = if regs.p.carry() { 1u8 } else { 0u8 };
    regs.p.set_carry((val & 1) != 0);
    let res = (val >> 1) | (old_c << ByteConst::HIGH_SHIFT);
    adc(regs, res);
    res
}

/// 非公式 `*ANC`: `A &= imm`、`N/Z` 更新、`C = N`。
pub fn anc(regs: &mut Registers, imm: u8) {
    regs.a &= imm;
    regs.p.update_nz(regs.a);
    regs.p.set_carry((regs.a & ByteConst::SIGN_BIT) != 0);
}

/// 非公式 `*ALR`: `t = A & imm`、`C = t & 1`、`A = t >> 1`、`N/Z` 更新。
pub fn alr(regs: &mut Registers, imm: u8) {
    let t = regs.a & imm;
    regs.p.set_carry((t & 1) != 0);
    regs.a = t >> 1;
    regs.p.update_nz(regs.a);
}

/// 非公式 `*ARR`: `t = A & imm`、キャリー付き右回転、`C = bit6`、`V = bit6 ^ bit5`。
pub fn arr(regs: &mut Registers, imm: u8) {
    let old_c = if regs.p.carry() { 1u8 } else { 0u8 };
    let t = regs.a & imm;
    let res = (t >> 1) | (old_c << ByteConst::HIGH_SHIFT);
    regs.a = res;
    regs.p.update_nz(res);
    let bit6 = (res >> ByteConst::BIT6_SHIFT) & 1;
    let bit5 = (res >> ByteConst::BIT5_SHIFT) & 1;
    regs.p.set_carry(bit6 != 0);
    regs.p.set_overflow((bit6 ^ bit5) != 0);
}

/// 非公式 `*AXS`（別名 `SBX`）: `X = (A & X) - imm`、`C = !borrow`、`N/Z` 更新（`V` 不変）。
pub fn axs(regs: &mut Registers, imm: u8) {
    let t = regs.a & regs.x;
    let (diff, borrow) = t.overflowing_sub(imm);
    regs.x = diff;
    regs.p.set_carry(!borrow);
    regs.p.update_nz(diff);
}

/// 非公式 `*XAA`: 決定論的定義として `A = X & imm`、`N/Z` 更新。
pub fn xaa(regs: &mut Registers, imm: u8) {
    regs.a = regs.x & imm;
    regs.p.update_nz(regs.a);
}

/// 非公式 `*LAS`: `v = m & SP`、`A = X = SP = v`、`N/Z` 更新。
pub fn las(regs: &mut Registers, val: u8) {
    let v = val & regs.sp;
    regs.a = v;
    regs.x = v;
    regs.sp = v;
    regs.p.update_nz(v);
}

/// 上位アドレスマスクストア系（`*SHA` / `*SHX` / `*SHY` / `*TAS`）の実書込先と値を算出します。
pub fn compute_masked_store(base: CpuAddr, eff: CpuAddr, src: u8) -> (CpuAddr, u8) {
    let masked = src & base.high_byte().wrapping_add(1);
    let target = if base.page_crossed(eff) {
        eff.with_high_byte(masked)
    } else {
        eff
    };
    (target, masked)
}
