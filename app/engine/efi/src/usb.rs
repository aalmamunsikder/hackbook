//! The map of the USB ports: a driver without a program that names the ports of this PC.
//!
//! macOS Tahoe reads the number of a port under another name than everything before it. A map with
//! only the old name switches all the ports off there. And Apple's own driver takes a map only for
//! the Mac model that is named in it, so the map has to follow when the person changes the model.

use crate::kext::Kext;
use crate::{below, text, way, Editor, State};
use hackbook_plist::{Change, Document, Entry, Kind, NewValue, Step, Value};
use std::sync::Arc;

/// The name in macOS before Tahoe, and the one since then.
const NAMES: [(&str, &str); 2] = [("port", "usb-port-number"), ("UsbConnector", "usb-port-type")];
const OF_APPLE: [&str; 2] = ["AppleUSBHostMergeProperties", "AppleUSBMergeNub"];
const PORTS: [&str; 2] = ["IOProviderMergeProperties", "ports"];

/// The entries of a map: where each one is, and the entry.
fn controllers(doc: &Document) -> Vec<(Vec<Step>, Entry<'_>)> {
    let dict = |path: &[Step]| doc.get(path).ok().flatten().filter(|entry| entry.kind() == Kind::Dict);
    let lists = ["IOKitPersonalities", "IOKitPersonalities_x86_64"].map(way);
    let all = lists.iter().filter_map(|list| Some((list, dict(list)?))).flat_map(|(list, all)| all.keys().map(|key| below(list, key)).collect::<Vec<_>>());
    all.filter_map(|path| Some((path.clone(), dict(&path)?))).filter(|(path, _)| dict(&ports(path)).is_some()).collect()
}

fn ports(controller: &[Step]) -> Vec<Step> {
    PORTS.iter().fold(controller.to_vec(), |path, key| below(&path, *key))
}

/// Whether this is the `Info.plist` of a map.
pub(crate) fn is_map(doc: &Document) -> bool {
    !controllers(doc).is_empty()
}

/// The values that macOS Tahoe misses.
fn missing(doc: &Document) -> Vec<Change> {
    let mut found = Vec::new();
    for (path, _) in controllers(doc) {
        let ports = ports(&path);
        let names: Vec<String> = doc.get(&ports).ok().flatten().map(|all| all.keys().map(str::to_owned).collect()).unwrap_or_default();
        for name in names {
            let port = below(&ports, name.as_str());
            let get = |key: &str| doc.get(&below(&port, key)).ok().flatten().map(|entry| entry.value());
            for (old, new) in NAMES {
                let value = match get(old) {
                    Some(Value::Data(bytes)) => NewValue::Data(bytes),
                    Some(Value::Integer(number)) => i64::try_from(number).map_or(NewValue::Integer(0), NewValue::Integer),
                    _ => continue,
                };
                if get(new).is_none() {
                    found.push(Change::Insert { path: port.clone(), key: new.into(), value });
                }
            }
        }
    }
    found
}

/// The Mac models that a map is for, if Apple's driver reads it.
fn models(doc: &Document) -> Vec<(Vec<Step>, String)> {
    controllers(doc).into_iter().filter_map(|(path, _)| {
        let word = |key: &str| doc.get(&below(&path, key)).ok().flatten().and_then(text);
        OF_APPLE.contains(&word("IOClass")?.as_str()).then_some(())?;
        Some((below(&path, "model"), word("model")?))
    }).collect()
}

fn document(kext: &Kext) -> Option<Document> {
    Document::read(kext.map.as_ref()?.to_vec()).ok()
}

impl Editor {
    /// The maps that are switched on, by their name, and that a change would help.
    fn maps(&self, needs: impl Fn(&Document) -> bool) -> Vec<String> {
        self.on_kexts().filter(|kext| document(kext).is_some_and(|doc| needs(&doc))).map(|kext| kext.path.clone()).collect()
    }

    pub(crate) fn old_maps(&self) -> Vec<String> {
        self.maps(|doc| !missing(doc).is_empty())
    }

    /// Maps that are only for other Mac models than this one.
    pub(crate) fn maps_for_others(&self, model: &str) -> Vec<String> {
        self.maps(|doc| {
            let models = models(doc);
            !model.is_empty() && !models.is_empty() && models.iter().all(|(_, for_model)| for_model != model)
        })
    }

    pub(crate) fn renew_maps(&self, next: &mut State) {
        for path in self.old_maps() {
            self.change_map(next, &path, missing);
        }
    }

    pub(crate) fn maps_for(&self, next: &mut State, paths: &[String], model: &str) {
        for path in paths {
            self.change_map(next, path, |doc| models(doc).into_iter().map(|(path, _)| Change::Set { path, value: NewValue::Text(model.into()) }).collect());
        }
    }

    /// The person has chosen another Mac model, so the maps for the one before go along.
    pub(crate) fn maps_follow(&self, next: &mut State) {
        let model = |state: &State| state.doc.get(&way("PlatformInfo/Generic/SystemProductName")).ok().flatten().and_then(text).filter(|model| !model.is_empty());
        let (Some(old), Some(new)) = (model(&self.now), model(next)) else { return };
        if old == new {
            return;
        }
        let mine = |kext: &&Kext| document(kext).is_some_and(|doc| {
            let models = models(&doc);
            !models.is_empty() && models.iter().all(|(_, model)| *model == old)
        });
        let paths: Vec<String> = next.kexts.iter().filter(mine).map(|kext| kext.path.clone()).collect();
        self.maps_for(next, &paths, &new);
    }

    /// A file that can't be changed stays as it is. The page then still names the problem.
    fn change_map(&self, next: &mut State, path: &str, changes: impl Fn(&Document) -> Vec<Change>) {
        let Some(kext) = next.kexts.iter_mut().find(|kext| kext.path == path) else { return };
        let Some(mut doc) = document(kext) else { return };
        let changes = changes(&doc);
        if changes.is_empty() || doc.apply(&changes).is_err() {
            return;
        }
        let bytes: Arc<[u8]> = Arc::from(doc.bytes());
        let file = self.spot.inside("Kexts", &format!("{}/{}", kext.path, kext.plist));
        let Some(place) = next.files.iter_mut().find(|(known, _)| known.eq_ignore_ascii_case(&file)).map(|(_, place)| place) else { return };
        // Back to what is on the drive: then there is nothing to write.
        let on_drive = self.first.files.keys().any(|known| known.eq_ignore_ascii_case(&file))
            && self.first.kexts.iter().any(|old| old.path == path && old.map.as_ref() == Some(&bytes));
        *place = (!on_drive).then(|| bytes.clone());
        kext.map = Some(bytes);
    }
}
