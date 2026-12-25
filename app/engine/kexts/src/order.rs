//! From the chosen kexts to the entries of `Kernel > Add`: nested plug-ins, version
//! limits, load order and the last checks (04, sections 3.11 and 3.14).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use hackbook_data::PciGroup;
use hackbook_types::{ComponentId, FileKind, FilePlacement, FileSource, KernelRange, KextId, MacRelease, PlannedKext, RelPath};

use crate::bundle::{BundleMeta, KextCatalogue};
use crate::choose::{hull, supported, Pick, PickMap, Picks};
use crate::facts::{Facts, Touch};
use crate::table::{BundleRow, Policy, Table, When};
use crate::usb::{usb_map_plist, USB_MAP_ID, USB_MAP_VERSION, USB_TOOL_BOX};
use crate::KextError;

/// OpenCore allows 192 characters with its own folder name and the end mark.
const MAX_PATH: usize = 180;
const KEXT_FOLDER: &str = "EFI/OC/Kexts";

/// One bundle on its way into the plan.
pub(crate) struct Node<'a> {
    /// Place in the table: kext, then plug-in. Decides wherever no rule does.
    pub key: (u16, usize),
    pub pick: &'a Pick<'a>,
    pub bundle: &'a BundleRow,
    pub component: Option<ComponentId>,
    pub meta: Cow<'a, BundleMeta>,
    pub kernel: KernelRange,
}

pub(crate) fn assemble(facts: &Facts, picks: &Picks) -> Result<(Vec<PlannedKext>, Vec<FilePlacement>), KextError> {
    let mut generated = Vec::new();
    let mut nodes = Vec::new();
    for pick in picks.values() {
        let kernel = pick.kernel.intersect(&supported(facts, pick.row));
        for build in pick.row.builds.iter().filter(|build| build.kernel.overlaps(&facts.target)) {
            for (place, bundle) in build.bundles.iter().enumerate() {
                if !uses(bundle.policy, facts, picks) {
                    continue;
                }
                let meta = match &build.component {
                    Some(component) => {
                        let meta = facts.input.catalogue.get(component, &bundle.path);
                        Cow::Borrowed(meta.ok_or_else(|| KextError::NotInCatalogue(bundle.path.to_string()))?)
                    }
                    None => {
                        let (meta, file) = usb_map(facts, &bundle.path)?;
                        generated.push(file);
                        Cow::Owned(meta)
                    }
                };
                fits_table(bundle, &meta)?;
                nodes.push(Node {
                    key: (pick.row.order, place),
                    pick,
                    bundle,
                    component: build.component.clone(),
                    meta,
                    kernel: kernel.intersect(&build.kernel),
                });
            }
        }
    }
    let mut nodes = sort(nodes)?;
    check_libraries(&mut nodes, &facts.target)?;
    check_result(&nodes)?;
    let planned = nodes.into_iter().map(|node| PlannedKext {
        id: node.pick.row.id.clone(),
        component: node.component,
        bundle_path: node.bundle.path.clone(),
        executable_path: node.meta.executable.clone(),
        plist_path: node.meta.plist.clone(),
        identifier: Some(node.meta.identifier.clone()),
        kernel: node.kernel,
        tier: node.pick.row.tier,
        rule: node.pick.rule.clone(),
        reason: node.pick.reason.clone(),
        evidence: node.pick.evidence,
        device: node.pick.devices.first().cloned(),
    });
    Ok((planned.collect(), generated))
}

/// Whether a nested plug-in is used. Kexts themselves are always `Always`.
pub(crate) fn uses(policy: Policy, facts: &Facts, picks: &PickMap) -> bool {
    let has = |kext: &'static str| picks.contains_key(&KextId::from_static(kext));
    match policy {
        Policy::Always => true,
        Policy::Never => false,
        Policy::WithoutRmi => !has("VoodooRMI"),
        Policy::WithoutVoodooSmbus => !has("VoodooSMBus"),
        Policy::WithSynapticsI2c => facts.has_touch(Touch::SynapticsI2c) && has("VoodooI2C"),
        Policy::BeforeTahoe => facts.release < MacRelease::Tahoe,
        Policy::WithPatchedBroadcom => !facts.hits(&When::AfterPatches(PciGroup::WifiBroadcom)).is_empty() && facts.release < MacRelease::Tahoe,
        Policy::WithSynapticsSmbus => facts.has_touch(Touch::SynapticsSmbus),
    }
}

/// Our own kext: its metadata and its one file.
fn usb_map(facts: &Facts, path: &RelPath) -> Result<(BundleMeta, FilePlacement), KextError> {
    let invalid = |problem: String| KextError::Invalid { name: path.to_string(), problem };
    let map = facts.input.usb_map.ok_or_else(|| invalid("there is no USB map".into()))?;
    let plist: RelPath = "Contents/Info.plist".parse().map_err(|_| invalid("bad path".into()))?;
    let file = FilePlacement {
        path: plist.under(&format!("{KEXT_FOLDER}/{path}")).map_err(|e| invalid(e.to_string()))?,
        kind: FileKind::Kext,
        source: FileSource::Generated(usb_map_plist(map, &facts.input.smbios.model, facts.release)?.into()),
    };
    let meta = BundleMeta {
        component: ComponentId::from_static("hackbook"),
        path: path.clone(),
        identifier: USB_MAP_ID.into(),
        version: USB_MAP_VERSION.into(),
        plist,
        executable: None,
        libraries: map.apple_names.then(|| (USB_TOOL_BOX.to_owned(), "1.0.0".to_owned())).into_iter().collect(),
        pci: Vec::new(),
    };
    Ok((meta, file))
}

/// The catalogue must describe the kext that our table means.
fn fits_table(bundle: &BundleRow, meta: &BundleMeta) -> Result<(), KextError> {
    let broken = |problem: &str| Err(KextError::Broken { name: bundle.path.to_string(), problem: problem.into() });
    if meta.identifier.is_empty() {
        return broken("no identifier");
    }
    if bundle.identifier.as_ref().is_some_and(|known| !known.eq_ignore_ascii_case(&meta.identifier)) {
        return broken("another identifier than expected");
    }
    if meta.executable.is_none() && !bundle.codeless {
        // It would load without its code and do nothing.
        return broken("the executable is missing");
    }
    Ok(())
}

/// The bundle that contains a nested one.
fn parent(path: &str) -> Option<&str> {
    path.rsplit_once("/Contents/PlugIns/").map(|(parent, _)| parent)
}

/// Puts everything after what it needs. Among the bundles that are ready, the lowest key
/// goes first, so there is exactly one result.
pub(crate) fn sort(nodes: Vec<Node>) -> Result<Vec<Node>, KextError> {
    let mut waits: Vec<BTreeSet<usize>> = Vec::with_capacity(nodes.len());
    for (own, node) in nodes.iter().enumerate() {
        let path = node.bundle.path.as_str();
        let needs = |other: &Node| {
            let nested = parent(path) == Some(other.bundle.path.as_str()) && !node.bundle.before_parent;
            nested
                || node.bundle.after.contains(&other.bundle.path)
                || node.meta.libraries.keys().any(|name| name.eq_ignore_ascii_case(&other.meta.identifier))
        };
        waits.push(nodes.iter().enumerate().filter(|(at, other)| *at != own && needs(other)).map(|(at, _)| at).collect());
    }
    let mut order = Vec::with_capacity(nodes.len());
    let mut open: BTreeSet<usize> = (0..nodes.len()).collect();
    let key = |at: &usize| nodes.get(*at).map(|node| (node.key, node.bundle.path.clone()));
    let is_free = |at: &usize, open: &BTreeSet<usize>| waits.get(*at).is_some_and(|w| w.is_disjoint(open));
    while let Some(next) = open.iter().filter(|at| is_free(at, &open)).min_by_key(|at| key(at)).copied() {
        open.remove(&next);
        order.push(next);
    }
    if !open.is_empty() {
        // Leave out those that only wait for the circle.
        loop {
            let needed: BTreeSet<usize> = open.iter().filter_map(|at| waits.get(*at)).flatten().copied().collect();
            let before = open.len();
            open.retain(|at| needed.contains(at));
            if open.len() == before {
                break;
            }
        }
        return Err(KextError::OrderCycle(open.iter().filter_map(|at| nodes.get(*at)).map(|n| n.bundle.path.to_string()).collect()));
    }
    let mut slots: Vec<Option<Node>> = nodes.into_iter().map(Some).collect();
    Ok(order.into_iter().filter_map(|at| slots.get_mut(at)?.take()).collect())
}

/// Every library is there, for all versions that the kext loads on. OpenCore would only
/// skip the kext without a word. The nodes are in load order, so limits travel along.
pub(crate) fn check_libraries(nodes: &mut [Node], target: &KernelRange) -> Result<(), KextError> {
    for at in 0..nodes.len() {
        let Some((node, before)) = nodes.get_mut(..=at).and_then(|part| part.split_last_mut()) else { continue };
        for library in node.meta.libraries.keys() {
            // Apple's own parts come with macOS.
            if library.to_ascii_lowercase().starts_with("com.apple.") || library.eq_ignore_ascii_case(&node.meta.identifier) {
                continue;
            }
            let same = before.iter().filter(|other| library.eq_ignore_ascii_case(&other.meta.identifier));
            let there = same.map(|other| other.kernel).reduce(|a, b| hull(&a, &b));
            let range = there.map(|range| node.kernel.intersect(&range)).filter(|range| range.overlaps(target));
            node.kernel = range.ok_or_else(|| KextError::DependencyMissing {
                name: node.bundle.path.to_string(),
                needs: library.clone(),
            })?;
        }
    }
    Ok(())
}

/// The last look at the result. A mistake here is always ours.
pub(crate) fn check_result(nodes: &[Node]) -> Result<(), KextError> {
    let mut paths = BTreeSet::new();
    let mut identifiers: BTreeMap<String, Vec<KernelRange>> = BTreeMap::new();
    for node in nodes {
        let path = node.bundle.path.as_str();
        let fail = |problem: &str| Err(KextError::Invalid { name: path.to_owned(), problem: problem.to_owned() });
        let plist = node.meta.plist.as_str();
        let executable = node.meta.executable.as_ref().map(RelPath::as_str).unwrap_or_default();
        if !paths.insert(node.bundle.path.without_case()) {
            return fail("the path is used twice");
        }
        if !path.ends_with(".kext") || !plist.ends_with(".plist") {
            return fail("a path has the wrong ending");
        }
        let allowed = |c: char| c.is_ascii_alphanumeric() || "._-/ ".contains(c);
        if ![path, plist, executable].into_iter().all(|text| text.chars().all(allowed)) {
            return fail("a path has a character that OpenCore does not accept");
        }
        if path.len() + 1 + plist.len().max(executable.len()) > MAX_PATH {
            return fail("the path is too long for OpenCore");
        }
        if node.kernel.is_empty() {
            return fail("the version limits exclude each other");
        }
        // OpenCore loads only the first of two kexts with one identifier.
        let ranges = identifiers.entry(node.meta.identifier.to_ascii_lowercase()).or_default();
        if ranges.iter().any(|range| range.overlaps(&node.kernel)) {
            return fail("another kext with the same identifier loads on the same macOS");
        }
        ranges.push(node.kernel);
    }
    Ok(())
}

pub(crate) fn check_catalogue(table: &Table, catalogue: &KextCatalogue) -> Vec<String> {
    let mut problems = Vec::new();
    let mut known = BTreeSet::new();
    let mut components = BTreeSet::new();
    for build in table.kexts.iter().flat_map(|row| &row.builds) {
        let Some(component) = &build.component else { continue };
        components.insert(component);
        for bundle in &build.bundles {
            known.insert((component, &bundle.path));
            match catalogue.get(component, &bundle.path) {
                None => problems.push(format!("{}: not in the catalogue", bundle.path)),
                Some(meta) => problems.extend(fits_table(bundle, meta).err().map(|e| e.to_string())),
            }
        }
    }
    let mut seen = BTreeSet::new();
    for meta in &catalogue.bundles {
        if !seen.insert((&meta.component, meta.path.without_case())) {
            problems.push(format!("{}: in the catalogue twice", meta.path));
        }
        // A new plug-in in a new version of a kext needs a decision first. A zip may hold
        // other kexts that we never use, so only the inside of our own ones counts.
        let ours = |path: &str| known.iter().any(|(_, own)| own.as_str() == path);
        let nested_in_ours = parent(meta.path.as_str()).is_some_and(ours);
        if components.contains(&meta.component) && nested_in_ours && !known.contains(&(&meta.component, &meta.path)) {
            problems.push(format!("{}: a plug-in that our table does not know", meta.path));
        }
    }
    problems
}
