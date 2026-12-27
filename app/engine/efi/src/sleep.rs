//! The repair for a PC that wakes up by itself: one table, and patches that give the methods of the firmware new names. Only
//! one of them without the others would do harm, so all of them are switched on and off together. Since version 1.5.0 the
//! files have it from the beginning, switched off, because macOS doesn't give out the tables that it is made from.

use crate::edit::{base, entries, new_value, push, put, EditError, List, NewFile};
use crate::{below, way, Editor};
use hackbook_build::Host;
use hackbook_plist::{Change, NewValue, Step, Value};
use hackbook_types::{AcpiPatch, AcpiPlan, GeneratedTable, TableFilter};
use std::sync::Arc;

const TABLE: &str = "SSDT-PRW.aml";
/// The methods of the firmware, and the names that the table has for them.
const NAMES: [([u8; 4], [u8; 4]); 2] = [(*b"GPRW", *b"XPRW"), (*b"UPRW", *b"YPRW")];

/// What startup files have of this repair. The plan is the table and its patches, as they are in the files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asleep {
    /// Nothing that does anything: patches that are left over without a table, all of them off, count as nothing too.
    Nothing,
    /// All of it is there and switched off.
    Waiting(AcpiPlan),
    InUse(AcpiPlan),
    /// Only a part is there or switched on, or something else renames the same methods. Nobody but the person may touch that.
    Unclear,
}

/// The entries of the repair, by what they do and not by their comments.
struct Entries {
    tables: Vec<Vec<Step>>,
    /// With the new name of the method.
    patches: Vec<(Vec<Step>, [u8; 4])>,
}

fn has(bytes: &[u8], name: [u8; 4]) -> bool {
    bytes.windows(4).any(|part| part == name)
}

/// The name of a table as OpenCore sees it with `NormalizeHeaders`: ? in place of every sign that can't be printed. A name
/// of zeros alone stands for every table, so it stays.
pub(crate) fn cleaned(name: &[u8]) -> Vec<u8> {
    let clean = |byte: &u8| if matches!(byte, 0x20..=0x7E) { *byte } else { b'?' };
    if name.iter().all(|byte| *byte == 0) { name.to_vec() } else { name.iter().map(clean).collect() }
}

fn with_clean_name(patch: &AcpiPatch) -> AcpiPatch {
    let mut patch = patch.clone();
    patch.table.oem_table_id = cleaned(&patch.table.oem_table_id).try_into().unwrap_or(patch.table.oem_table_id);
    patch
}

/// The same table and the same patches. Comments don't count, because older versions have written other ones. A name of a
/// table that OpenCore has cleaned is still the same name.
fn is_same(a: &AcpiPlan, b: &AcpiPlan) -> bool {
    let tables = |plan: &AcpiPlan| plan.tables.iter().map(|table| table.bytes.clone()).collect::<Vec<_>>();
    let patches = |plan: &AcpiPlan| plan.patches.iter().map(|patch| AcpiPatch { comment: String::new(), ..with_clean_name(patch) }).collect::<Vec<_>>();
    tables(a) == tables(b) && patches(a) == patches(b)
}

/// The table of the repair as it is on the drive. The findings need it, and they read no files.
pub(crate) fn on_drive(host: &dyn Host, spot: &crate::Spot) -> Option<Arc<[u8]>> {
    let place = spot.inside(List::Tables.folder(), TABLE);
    let file = spot.files.iter().find(|file| file.eq_ignore_ascii_case(&place))?;
    host.read(&spot.efi.join(file), 4 << 20).ok().map(Arc::from)
}

impl Editor {
    /// The table of the repair as it will be saved.
    pub(crate) fn sleep_table(&self) -> Option<Arc<[u8]>> {
        match self.now.files.get(self.file(&self.spot.inside(List::Tables.folder(), TABLE))?)? {
            Some(bytes) => Some(bytes.clone()),
            None => self.prw.clone(),
        }
    }

    fn bytes_in(&self, entry: &[Step], key: &str) -> Vec<u8> {
        match self.get(&below(entry, key)).map(|entry| entry.value()) {
            Some(Value::Data(bytes)) => bytes.to_vec(),
            _ => Vec::new(),
        }
    }

    fn sleep_entries(&self) -> Entries {
        let listed = entries(&self.now.doc, List::Tables).into_iter().enumerate();
        let tables = listed.filter(|(_, file)| file.eq_ignore_ascii_case(TABLE)).map(|(index, _)| below(&way(List::Tables.place()), index)).collect();
        let patches = self.items("ACPI/Patch").into_iter().filter_map(|(path, _)| {
            let (find, replace) = (self.bytes_in(&path, "Find"), self.bytes_in(&path, "Replace"));
            let (_, new) = NAMES.into_iter().find(|(old, new)| has(&find, *old) && has(&replace, *new))?;
            Some((path, new))
        }).collect();
        Entries { tables, patches }
    }

    /// Nothing for a patch with a value that Hackbook can't read.
    fn patch_at(&self, entry: &[Step]) -> Option<AcpiPatch> {
        let number = |key: &str| match self.get(&below(entry, key)).map(|entry| entry.value()) {
            None => Some(0),
            Some(Value::Integer(number)) => u32::try_from(number).ok(),
            Some(_) => None,
        };
        let bytes = |key: &str| self.bytes_in(entry, key);
        let base = self.text_in(entry, "Base");
        Some(AcpiPatch {
            comment: self.text_in(entry, "Comment"),
            table: TableFilter { signature: bytes("TableSignature").try_into().unwrap_or_default(), oem_table_id: bytes("OemTableId").try_into().unwrap_or_default(), length: number("TableLength")? },
            base: if base.is_empty() { None } else { Some(base.parse().ok()?) },
            base_skip: number("BaseSkip")?,
            find: bytes("Find").into(),
            mask: bytes("Mask").into(),
            replace: bytes("Replace").into(),
            replace_mask: bytes("ReplaceMask").into(),
            count: number("Count")?,
            skip: number("Skip")?,
            limit: number("Limit")?,
        })
    }

    /// What these files have of the repair.
    pub fn asleep(&self, host: &dyn Host) -> Asleep {
        let Entries { tables, patches } = self.sleep_entries();
        let entry = match &tables[..] {
            // Files that can only be looked at can't get it.
            [] if self.can_change() && (patches.is_empty() || self.are_left_over(host, &patches)) => return Asleep::Nothing,
            [entry] => entry,
            _ => return Asleep::Unclear,
        };
        let Some(bytes) = self.content(host, List::Tables, TABLE) else { return Asleep::Unclear };
        let on = self.is_on(entry);
        // If the table is in use, a patch that is off does nothing, so only the others count.
        let used: Vec<_> = patches.iter().filter(|(path, _)| !on || self.is_on(path)).collect();
        // Each new name that the table uses comes from exactly one patch, and no other method is renamed.
        let fits = NAMES.iter().all(|(_, new)| used.iter().filter(|(_, other)| other == new).count() == usize::from(has(&bytes, *new)));
        let whole: Option<Vec<_>> = used.iter().map(|(path, _)| self.patch_at(path)).collect();
        let (Some(whole), Ok(file_name)) = (whole, TABLE.parse()) else { return Asleep::Unclear };
        if !fits || used.iter().any(|(path, _)| self.is_on(path) != on) {
            return Asleep::Unclear;
        }
        let table = GeneratedTable { file_name, comment: self.text_in(entry, "Comment"), bytes: bytes.into() };
        let plan = AcpiPlan { tables: vec![table], patches: whole, ..AcpiPlan::default() };
        match on {
            true => Asleep::InUse(plan),
            false if self.can_change() => Asleep::Waiting(plan),
            false => Asleep::Unclear,
        }
    }

    /// Somebody has removed the table and left its patches. They do nothing if all of them are off and no other table that is
    /// listed uses their names.
    fn are_left_over(&self, host: &dyn Host, patches: &[(Vec<Step>, [u8; 4])]) -> bool {
        let other = |file: &String| self.content(host, List::Tables, file).is_none_or(|bytes| NAMES.iter().any(|(_, new)| has(&bytes, *new)));
        !patches.iter().any(|(path, _)| self.is_on(path)) && !entries(&self.now.doc, List::Tables).iter().any(other)
    }

    /// Whether only a part of the repair is switched on: the table without a patch that it needs, or a patch without the table.
    pub(crate) fn half_asleep(&self) -> bool {
        let Entries { tables, patches } = self.sleep_entries();
        let (in_use, bytes) = (tables.iter().any(|path| self.is_on(path)), self.sleep_table());
        !tables.is_empty() && NAMES.iter().any(|(_, new)| {
            let mut own = patches.iter().filter(|(_, other)| other == new).peekable();
            // Without the file nobody knows what it needs, so it is what the list has.
            let needed = in_use && bytes.as_ref().map_or(own.peek().is_some(), |bytes| has(bytes, *new));
            needed != own.any(|(path, _)| self.is_on(path))
        })
    }

    /// The way back for that: without any of it, the firmware works as it came.
    pub(crate) fn wake_as_before(&self, next: &mut crate::State) -> Result<(), EditError> {
        let Entries { tables, patches } = self.sleep_entries();
        tables.into_iter().chain(patches.into_iter().map(|(path, _)| path)).filter(|path| self.is_on(path))
            .try_for_each(|path| put(&mut next.doc, &below(&path, "Enabled"), NewValue::Bool(false)))
    }

    /// Switches the repair on. What waits in the files is only switched on if it is the same as `plan`, and else replaced.
    /// The patches name their table as OpenCore will see it, because the table must never be in use without them.
    pub fn keep_asleep(&mut self, host: &dyn Host, plan: &AcpiPlan) -> Result<(), EditError> {
        if !self.can_change() {
            return Err(EditError::ReadOnly);
        }
        let [table] = &plan.tables[..] else { return Err(EditError::Other) };
        if table.file_name.as_str() != TABLE {
            return Err(EditError::Other);
        }
        let waiting = match self.asleep(host) {
            Asleep::InUse(_) => return Ok(()),
            Asleep::Unclear => return Err(EditError::Other),
            Asleep::Nothing => None,
            Asleep::Waiting(there) => Some(there),
        };
        let Entries { tables, patches } = self.sleep_entries();
        let on = |next: &mut crate::State, path: &[Step]| put(&mut next.doc, &below(path, "Enabled"), NewValue::Bool(true));
        let mut next = self.now.clone();
        if waiting.is_some_and(|there| is_same(&there, plan)) {
            tables.iter().chain(patches.iter().map(|(path, _)| path)).try_for_each(|path| on(&mut next, path))?;
            for (path, name) in self.unclean_names(|entry| patches.iter().any(|(path, _)| path == entry)) {
                put(&mut next.doc, &path, NewValue::Data(name))?;
            }
        } else {
            let cleans = self.cleans_names();
            // Such a name comes from a start with clean names. Without the setting, no table has it.
            if !cleans && plan.patches.iter().any(|patch| patch.table.oem_table_id.contains(&b'?')) {
                return Err(EditError::Other);
            }
            next = self.with_files(List::Tables, vec![NewFile { path: TABLE.into(), bytes: table.bytes.0.clone() }], None)?;
            tables.iter().try_for_each(|path| on(&mut next, path))?;
            // From the end, so that the numbers of the others stay right.
            for (path, _) in patches.into_iter().rev() {
                next.doc.apply(&[Change::Remove { path }])?;
            }
            plan.patches.iter().try_for_each(|patch| add_patch(&mut next, &if cleans { with_clean_name(patch) } else { patch.clone() }))?;
        }
        self.step(next);
        Ok(())
    }
}

fn add_patch(next: &mut crate::State, patch: &AcpiPatch) -> Result<(), EditError> {
    let list = way("ACPI/Patch");
    let Some(NewValue::Dict(mut entry)) = base(&below(&list, 0)).map(new_value) else { return Err(EditError::Other) };
    let number = |number: u32| NewValue::Integer(number.into());
    let bytes = |bytes: &[u8]| NewValue::Data(bytes.to_vec());
    for (key, value) in &mut entry {
        *value = match key.as_str() {
            "Base" => NewValue::Text(patch.base.as_ref().map(ToString::to_string).unwrap_or_default()),
            "BaseSkip" => number(patch.base_skip),
            "Comment" => NewValue::Text(patch.comment.clone()),
            "Count" => number(patch.count),
            "Enabled" => NewValue::Bool(true),
            "Find" => bytes(&patch.find.0),
            "Limit" => number(patch.limit),
            "Mask" => bytes(&patch.mask.0),
            "OemTableId" => bytes(&patch.table.oem_table_id),
            "Replace" => bytes(&patch.replace.0),
            "ReplaceMask" => bytes(&patch.replace_mask.0),
            "Skip" => number(patch.skip),
            "TableLength" => number(patch.table.length),
            "TableSignature" => bytes(&patch.table.signature),
            _ => continue,
        };
    }
    push(&mut next.doc, &list, NewValue::Dict(entry))
}
