//! Surgical Intel VT-d (`DMAR`) table patcher for native `AppleVTD`.
//!
//! Many OEM BIOS `DMAR` tables contain `RMRR` (Reserved Memory Region Reporting) blocks
//! that prevent `AppleVTD` from attaching (e.g. USB xHCI `00:14.0` and Intel ME `00:16.x`),
//! while also declaring an `RMRR` for the Intel integrated graphics stolen/framebuffer memory
//! (`00:02.0`). Stripping the iGPU `RMRR` can cause silent DMA corruption or kernel panics
//! when `AppleVTD` is active on Comet Lake / Gen9+ UHD graphics.
//!
//! [`patch`] parses a raw OEM `DMAR` table, preserves all `DRHD` units, optionally preserves
//! an iGPU-only (`00:02.0`) `RMRR`, strips all other `RMRR` entries, clears
//! `DMA_CTRL_PLATFORM_OPT_IN_FLAG` (bit 2, `0x04`) to match real Mac `DMAR` flags (`0x01`),
//! and recomputes the ACPI length and checksum. Pure and panic-free on any input.

use crate::table::{array, checksum, HEADER};

/// Minimum size of an ACPI `DMAR` table header (36-byte SDT header + 12-byte DMAR fields).
const DMAR_HEADER: usize = HEADER + 12;
const REMAP_DRHD: u16 = 0;
const REMAP_RMRR: u16 = 1;
/// `DMA_CTRL_PLATFORM_OPT_IN_FLAG` (bit 2) in `DMAR.Flags`.
const FLAG_PLATFORM_OPT_IN: u8 = 0x04;
/// PCI Endpoint Device Scope type in Intel VT-d spec.
const SCOPE_PCI_ENDPOINT: u8 = 0x01;
/// Offset of Device Scope entries inside an `RMRR` structure (after 24-byte RMRR header).
const RMRR_SCOPES_AT: usize = 24;

/// Policy for patching an OEM `DMAR` table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmarPolicy {
    /// Keep an `RMRR` block when its only device scope is the Intel iGPU at `00:02.0`.
    pub keep_igpu_rmrr: bool,
    /// Clear `DMA_CTRL_PLATFORM_OPT_IN_FLAG` (`0x04`) in `DMAR.Flags`.
    pub clear_opt_in_flag: bool,
}

impl Default for DmarPolicy {
    fn default() -> Self {
        Self { keep_igpu_rmrr: true, clear_opt_in_flag: true }
    }
}

/// Result of patching a valid OEM `DMAR` table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchedDmar {
    /// Finished `SSDT-DMAR.aml` bytes with updated length and valid ACPI checksum.
    pub bytes: Vec<u8>,
    pub drhd_count: usize,
    pub kept_rmrr_ranges: Vec<(u64, u64)>,
    pub stripped_rmrr_count: usize,
    pub original_flags: u8,
    pub patched_flags: u8,
}

/// Why an input table could not be patched as `DMAR`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DmarError {
    #[error("table is not a DMAR table or is shorter than the DMAR header")]
    NotDmar,
    #[error("DMAR length field does not fit inside the table bytes")]
    Truncated,
    #[error("a DMAR remapping structure has an invalid length")]
    MalformedEntry,
    #[error("DMAR contains no DRHD remapping hardware units")]
    NoDrhd,
}

/// Patches a raw OEM `DMAR` table according to `policy`.
///
/// Always validates bounds and structure lengths before reading, never panics on malformed
/// or hostile tables, and guarantees `checksum(&out.bytes) == 0`.
pub fn patch(raw: &[u8], policy: DmarPolicy) -> Result<PatchedDmar, DmarError> {
    if raw.len() < DMAR_HEADER || raw.get(..4) != Some(b"DMAR") {
        return Err(DmarError::NotDmar);
    }
    let declared_len = u32::from_le_bytes(array(raw, 4).ok_or(DmarError::Truncated)?) as usize;
    if declared_len < DMAR_HEADER || declared_len > raw.len() {
        return Err(DmarError::Truncated);
    }
    let table = raw.get(..declared_len).ok_or(DmarError::Truncated)?;

    let mut out = Vec::with_capacity(declared_len);
    out.extend_from_slice(table.get(..DMAR_HEADER).ok_or(DmarError::Truncated)?);

    let original_flags = *out.get(HEADER + 1).ok_or(DmarError::Truncated)?;
    let patched_flags = if policy.clear_opt_in_flag { original_flags & !FLAG_PLATFORM_OPT_IN } else { original_flags };
    if let Some(slot) = out.get_mut(HEADER + 1) {
        *slot = patched_flags;
    }

    let mut drhd_count = 0usize;
    let mut kept_rmrr_ranges = Vec::new();
    let mut stripped_rmrr_count = 0usize;
    let mut at = DMAR_HEADER;

    while at < table.len() {
        let kind = u16::from_le_bytes(array(table, at).ok_or(DmarError::MalformedEntry)?);
        let len = u16::from_le_bytes(array(table, at + 2).ok_or(DmarError::MalformedEntry)?) as usize;
        if len < 4 {
            return Err(DmarError::MalformedEntry);
        }
        let end = at.checked_add(len).filter(|&e| e <= table.len()).ok_or(DmarError::MalformedEntry)?;
        let entry = table.get(at..end).ok_or(DmarError::MalformedEntry)?;

        match kind {
            REMAP_DRHD => {
                drhd_count += 1;
                out.extend_from_slice(entry);
            }
            REMAP_RMRR => {
                if policy.keep_igpu_rmrr && is_igpu_only_rmrr(entry) {
                    let base = u64::from_le_bytes(array(entry, 8).ok_or(DmarError::MalformedEntry)?);
                    let limit = u64::from_le_bytes(array(entry, 16).ok_or(DmarError::MalformedEntry)?);
                    kept_rmrr_ranges.push((base, limit));
                    out.extend_from_slice(entry);
                } else {
                    stripped_rmrr_count += 1;
                }
            }
            _ => {
                // Preserve non-RMRR structures (ATSR, RHSA, ANDD, SATC).
                out.extend_from_slice(entry);
            }
        }
        at = end;
    }

    if drhd_count == 0 {
        return Err(DmarError::NoDrhd);
    }

    let new_len = u32::try_from(out.len()).map_err(|_| DmarError::MalformedEntry)?;
    if let Some(len_slot) = out.get_mut(4..8) {
        len_slot.copy_from_slice(&new_len.to_le_bytes());
    }
    if let Some(csum_slot) = out.get_mut(9) {
        *csum_slot = 0;
    }
    let csum = 0u8.wrapping_sub(checksum(&out));
    if let Some(csum_slot) = out.get_mut(9) {
        *csum_slot = csum;
    }

    Ok(PatchedDmar { bytes: out, drhd_count, kept_rmrr_ranges, stripped_rmrr_count, original_flags, patched_flags })
}

/// Returns `true` iff `entry` is an `RMRR` whose device scope list contains a single
/// PCI Endpoint at `00:02.0` (Intel integrated graphics).
fn is_igpu_only_rmrr(entry: &[u8]) -> bool {
    if entry.len() < RMRR_SCOPES_AT + 8 {
        return false;
    }
    let mut at = RMRR_SCOPES_AT;
    let mut scope_count = 0usize;
    let mut is_igpu = false;

    while at < entry.len() {
        let Some(scope_type) = entry.get(at).copied() else { return false };
        let Some(scope_len) = entry.get(at + 1).copied().map(usize::from) else { return false };
        if scope_len < 6 {
            return false;
        }
        let Some(end) = at.checked_add(scope_len).filter(|&e| e <= entry.len()) else { return false };
        let Some(scope) = entry.get(at..end) else { return false };
        scope_count += 1;

        // Single-hop PCI endpoint on bus 0, device 2, function 0 -> length == 8 bytes:
        // [type=0x01, len=8, reserved(2), enum_id=0, start_bus=0x00, dev=0x02, func=0x00]
        if scope_type == SCOPE_PCI_ENDPOINT && scope.len() == 8 {
            let start_bus = scope.get(5).copied();
            let dev = scope.get(6).copied();
            let func = scope.get(7).copied();
            if start_bus == Some(0x00) && dev == Some(0x02) && func == Some(0x00) {
                is_igpu = true;
            }
        }
        at = end;
    }

    scope_count == 1 && is_igpu
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_drhd(flags: u8, reg_base: u64, scope: &[u8]) -> Vec<u8> {
        let len = (16 + scope.len()) as u16;
        let mut v = Vec::new();
        v.extend_from_slice(&REMAP_DRHD.to_le_bytes());
        v.extend_from_slice(&len.to_le_bytes());
        v.push(flags);
        v.push(0); // reserved
        v.extend_from_slice(&0u16.to_le_bytes()); // segment 0
        v.extend_from_slice(&reg_base.to_le_bytes());
        v.extend_from_slice(scope);
        v
    }

    fn make_rmrr(base: u64, limit: u64, dev: u8, func: u8) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&REMAP_RMRR.to_le_bytes());
        v.extend_from_slice(&32u16.to_le_bytes()); // 24 header + 8 device scope
        v.extend_from_slice(&0u16.to_le_bytes()); // reserved
        v.extend_from_slice(&0u16.to_le_bytes()); // segment 0
        v.extend_from_slice(&base.to_le_bytes());
        v.extend_from_slice(&limit.to_le_bytes());
        // PCI Endpoint scope: bus 0, dev, func
        v.extend_from_slice(&[SCOPE_PCI_ENDPOINT, 8, 0, 0, 0, 0x00, dev, func]);
        v
    }

    fn make_dmar(flags: u8, entries: &[Vec<u8>]) -> Vec<u8> {
        let mut raw = vec![0u8; DMAR_HEADER];
        raw[0..4].copy_from_slice(b"DMAR");
        raw[8] = 1; // revision
        raw[10..16].copy_from_slice(b"INTEL ");
        raw[16..24].copy_from_slice(b"EDK2    ");
        raw[HEADER] = 38; // HAW = 39-bit
        raw[HEADER + 1] = flags;
        for e in entries {
            raw.extend_from_slice(e);
        }
        let len = raw.len() as u32;
        raw[4..8].copy_from_slice(&len.to_le_bytes());
        let csum = 0u8.wrapping_sub(checksum(&raw));
        raw[9] = csum;
        raw
    }

    #[test]
    fn surgical_patch_keeps_igpu_rmrr_and_strips_usb_and_me() {
        let drhd0 = make_drhd(0x00, 0xFED9_0000, &[SCOPE_PCI_ENDPOINT, 8, 0, 0, 0, 0x00, 0x02, 0x00]); // 24 B
        let drhd1 = make_drhd(0x01, 0xFED9_1000, &[0x03, 8, 0, 0, 2, 0x00, 0x1E, 0x07, 0x04, 8, 0, 0, 0, 0x00, 0x1E, 0x06]); // 32 B
        let rmrr_usb = make_rmrr(0x4000_0000, 0x4001_FFFF, 0x14, 0x00); // 32 B
        let rmrr_igpu = make_rmrr(0x5800_0000, 0x5C7F_FFFF, 0x02, 0x00); // 32 B (72 MB)
        let rmrr_me = make_rmrr(0x4002_0000, 0x4002_FFFF, 0x16, 0x07); // 32 B
        let oem = make_dmar(0x05, &[drhd0, drhd1, rmrr_usb, rmrr_igpu, rmrr_me]);
        assert_eq!(oem.len(), 200);
        assert_eq!(checksum(&oem), 0);

        let patched = patch(&oem, DmarPolicy::default()).unwrap();
        assert_eq!(patched.bytes.len(), 136);
        assert_eq!(checksum(&patched.bytes), 0);
        assert_eq!(patched.drhd_count, 2);
        assert_eq!(patched.stripped_rmrr_count, 2);
        assert_eq!(patched.kept_rmrr_ranges, vec![(0x5800_0000, 0x5C7F_FFFF)]);
        assert_eq!(patched.original_flags, 0x05);
        assert_eq!(patched.patched_flags, 0x01);

        // With keep_igpu_rmrr = false, all 3 RMRRs are stripped -> 104 B.
        let stripped_all = patch(&oem, DmarPolicy { keep_igpu_rmrr: false, clear_opt_in_flag: false }).unwrap();
        assert_eq!(stripped_all.bytes.len(), 104);
        assert_eq!(checksum(&stripped_all.bytes), 0);
        assert_eq!(stripped_all.stripped_rmrr_count, 3);
        assert!(stripped_all.kept_rmrr_ranges.is_empty());
        assert_eq!(stripped_all.patched_flags, 0x05);
    }

    #[test]
    fn hostile_and_malformed_tables_never_panic() {
        assert_eq!(patch(b"", DmarPolicy::default()), Err(DmarError::NotDmar));
        assert_eq!(patch(b"DSDT\x30\x00\x00\x00", DmarPolicy::default()), Err(DmarError::NotDmar));

        // Zero-length entry would infinite-loop if unchecked.
        let mut zero_len = make_dmar(0x01, &[]);
        zero_len.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
        let l = zero_len.len() as u32;
        zero_len[4..8].copy_from_slice(&l.to_le_bytes());
        assert_eq!(patch(&zero_len, DmarPolicy::default()), Err(DmarError::MalformedEntry));

        // No DRHD entries -> refused.
        let no_drhd = make_dmar(0x01, &[make_rmrr(0x5800_0000, 0x5C7F_FFFF, 0x02, 0x00)]);
        assert_eq!(patch(&no_drhd, DmarPolicy::default()), Err(DmarError::NoDrhd));
    }
}
