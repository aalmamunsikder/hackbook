//! A made-up UDisks2 on a private bus, with made-up drives, a made-up `/sys` and `/proc`,
//! and folders instead of volumes. It writes down every call that would change something.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::os::fd::OwnedFd as StdFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use zbus::blocking::connection::Builder;
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::{ObjectPath, OwnedFd, OwnedObjectPath, OwnedValue, Value};
use zbus::Message;

use crate::linux::{Places, UDisks};

pub const BLOCK: &str = "org.freedesktop.UDisks2.Block";
pub const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
pub const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
pub const TABLE: &str = "org.freedesktop.UDisks2.PartitionTable";
pub const PARTITION: &str = "org.freedesktop.UDisks2.Partition";
pub const ENCRYPTED: &str = "org.freedesktop.UDisks2.Encrypted";
/// The kernel gives this number to no real disk. The parts that are made here get the number of the disk with the test
/// folder, and the two must not meet.
const MAJOR: u32 = 240;
/// Made up. Must never be seen outside.
pub const SERIAL: &str = "SECRETSERIAL";

type Properties = HashMap<String, Value<'static>>;
type Objects = HashMap<OwnedObjectPath, HashMap<String, Properties>>;
type Hook = Box<dyn FnMut(&mut World, usize, &str) + Send>;

/// A folder for one test. It is gone afterwards.
pub struct TestFolder(pub PathBuf);

impl TestFolder {
    pub fn new() -> Self {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let base = fs::canonicalize(std::env::temp_dir()).unwrap();
        // Short: the name of a socket has a limit.
        let folder = base.join(format!("hbu-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir(&folder).unwrap();
        TestFolder(folder)
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn write(path: &Path, bytes: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

pub fn block(name: &str) -> OwnedObjectPath {
    ObjectPath::try_from(format!("/org/freedesktop/UDisks2/block_devices/{name}")).unwrap().into()
}

fn none() -> Value<'static> {
    ObjectPath::try_from("/").unwrap().into()
}

fn bytes(text: &str) -> Value<'static> {
    Value::from([text.as_bytes(), &[0]].concat())
}

/// One changing call.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub object: String,
    pub member: String,
    /// Everything that was sent with it, as text.
    pub sent: String,
    /// The message allows the system to ask for a password.
    pub may_ask: bool,
}

/// A partition of a made-up drive.
#[derive(Clone)]
pub struct Vol {
    pub usage: &'static str,
    pub kind: &'static str,
    pub label: &'static str,
    pub part_kind: &'static str,
    pub offset: u64,
    /// 0 means up to the end of the drive.
    pub size: u64,
    pub files: Vec<&'static str>,
    pub mounted: bool,
}

pub fn fat(files: &[&'static str]) -> Vol {
    Vol {
        usage: "filesystem",
        kind: "vfat",
        label: "HOLIDAY",
        part_kind: "0x0c",
        offset: 1 << 20,
        size: 0,
        files: files.to_vec(),
        mounted: true,
    }
}

#[derive(Clone)]
pub struct Spec {
    pub name: &'static str,
    pub vendor: &'static str,
    pub model: &'static str,
    pub serial: &'static str,
    pub bus: &'static str,
    pub removable: bool,
    pub size: u64,
    pub vols: Vec<Vol>,
}

pub fn stick(name: &'static str, vols: Vec<Vol>) -> Spec {
    Spec { name, vendor: "SanDisk", model: "Ultra", serial: SERIAL, bus: "usb", removable: true, size: 32_000_000_000, vols }
}

pub struct World {
    pub objects: Objects,
    pub calls: Vec<Call>,
    /// All calls, reading ones too.
    pub count: usize,
    /// Runs before every call is answered, with its number and name.
    pub hook: Option<Hook>,
    /// Members that fail, with the name of the error.
    pub errors: HashMap<&'static str, &'static str>,
    /// Properties of the partition that the next format makes.
    pub made: Vec<(&'static str, &'static str, Value<'static>)>,
    pub made_elsewhere: Option<OwnedObjectPath>,
    pub root: PathBuf,
    pub media: PathBuf,
    /// Volume -> folder.
    pub folders: HashMap<OwnedObjectPath, PathBuf>,
    /// Told to everybody before the next answer.
    signals: Vec<(OwnedObjectPath, Vec<String>)>,
    pub inhibitor: Option<fs::File>,
    clock: u64,
    folder_count: u32,
}

impl World {
    /// The file that plays the second partition of a disk.
    pub fn area(&self, disk: &str) -> PathBuf {
        self.media.join(format!("{disk}2.area"))
    }

    pub fn plug(&mut self, spec: Spec) {
        self.clock += 1;
        let drive = drive_path(&spec);
        let time = 1_797_000_000_000_000_u64 + self.clock;
        let mut p = Properties::new();
        for (name, text) in [
            ("Vendor", spec.vendor),
            ("Model", spec.model),
            ("Serial", spec.serial),
            ("Revision", "1.00"),
            ("Id", "by-id-example"),
            ("ConnectionBus", spec.bus),
        ] {
            p.insert(name.into(), text.into());
        }
        p.extend([
            ("MediaRemovable".to_owned(), spec.removable.into()),
            ("MediaAvailable".to_owned(), true.into()),
            ("Optical".to_owned(), false.into()),
            ("Size".to_owned(), spec.size.into()),
            ("TimeDetected".to_owned(), time.into()),
            ("TimeMediaDetected".to_owned(), time.into()),
        ]);
        self.objects.insert(drive.clone(), [(DRIVE.to_owned(), p)].into());

        let way = if spec.bus == "usb" { "devices/pci0000:00/usb1/1-1/host1" } else { "devices/pci0000:00/ata1/host2" };
        let folder = self.root.join("sys").join(way).join("block").join(spec.name);
        let minor = 16 * u32::from(spec.name.as_bytes().last().unwrap() - b'a');
        for (file, text) in [
            ("queue/logical_block_size", "512".to_owned()),
            ("removable", u8::from(spec.removable).to_string()),
            ("ro", "0".to_owned()),
            ("size", (spec.size / 512).to_string()),
            ("dev", format!("{MAJOR}:{minor}")),
        ] {
            write(&folder.join(file), text);
        }
        fs::create_dir_all(folder.join("holders")).unwrap();
        fs::create_dir_all(folder.join("slaves")).unwrap();
        fs::create_dir_all(self.root.join("sys/block")).unwrap();
        std::os::unix::fs::symlink(Path::new("..").join(way).join("block").join(spec.name), self.sys(spec.name)).unwrap();

        self.add_block(spec.name, &drive, rustix::fs::makedev(MAJOR, minor), spec.size);
        let mut parts = Vec::new();
        for (index, vol) in spec.vols.iter().enumerate() {
            let number = u32::try_from(index).unwrap() + 1;
            let size = if vol.size == 0 { spec.size - vol.offset } else { vol.size };
            let device = rustix::fs::makedev(MAJOR, minor + number);
            parts.push(self.add_part(spec.name, &drive, number, device, vol.offset, size, vol.part_kind, "1234abcd-0"));
            self.add_files(parts.last().unwrap().clone(), vol);
        }
        if !parts.is_empty() {
            self.set_table(spec.name, "dos", parts);
        }
    }

    fn sys(&self, name: &str) -> PathBuf {
        self.root.join("sys/block").join(name)
    }

    fn add_block(&mut self, name: &str, drive: &OwnedObjectPath, number: u64, size: u64) -> OwnedObjectPath {
        let object = block(name);
        let mut p = Properties::new();
        p.extend([
            ("Device".to_owned(), bytes(&format!("/dev/{name}"))),
            ("DeviceNumber".to_owned(), number.into()),
            ("Drive".to_owned(), drive.clone().into()),
            ("Size".to_owned(), size.into()),
            ("ReadOnly".to_owned(), false.into()),
            ("HintSystem".to_owned(), false.into()),
            ("HintIgnore".to_owned(), false.into()),
            ("MDRaid".to_owned(), none()),
            ("MDRaidMember".to_owned(), none()),
            ("CryptoBackingDevice".to_owned(), none()),
            ("Configuration".to_owned(), Value::from(Vec::<(String, HashMap<String, Value<'static>>)>::new())),
        ]);
        for id in ["IdUsage", "IdType", "IdVersion", "IdLabel", "IdUUID"] {
            p.insert(id.into(), "".into());
        }
        self.objects.insert(object.clone(), [(BLOCK.to_owned(), p)].into());
        object
    }

    #[allow(clippy::too_many_arguments)]
    fn add_part(
        &mut self,
        disk: &str,
        drive: &OwnedObjectPath,
        number: u32,
        device: u64,
        offset: u64,
        size: u64,
        kind: &str,
        uuid: &str,
    ) -> OwnedObjectPath {
        let name = format!("{disk}{number}");
        let object = self.add_block(&name, drive, device, size);
        let part = Properties::from([
            ("Number".to_owned(), number.into()),
            ("Offset".to_owned(), offset.into()),
            ("Size".to_owned(), size.into()),
            ("Type".to_owned(), Value::from(kind.to_owned())),
            ("UUID".to_owned(), Value::from(format!("{uuid}{}", if uuid.len() == 36 { "" } else { "1" }))),
            ("Table".to_owned(), block(disk).into()),
            ("IsContainer".to_owned(), false.into()),
        ]);
        self.objects.get_mut(&object).unwrap().insert(PARTITION.into(), part);
        let folder = self.sys(disk).join(&name);
        write(&folder.join("partition"), number.to_string());
        write(&folder.join("dev"), format!("{}:{}", rustix::fs::major(device), rustix::fs::minor(device)));
        fs::create_dir_all(folder.join("holders")).unwrap();
        object
    }

    /// Gives a volume a file system, and a folder with files.
    pub fn add_files(&mut self, object: OwnedObjectPath, vol: &Vol) {
        for (name, text) in [("IdUsage", vol.usage), ("IdType", vol.kind), ("IdLabel", vol.label)] {
            self.set(&object, BLOCK, name, text.into());
        }
        if vol.usage != "filesystem" {
            return;
        }
        self.folder_count += 1;
        let folder = self.media.join(format!("volume{}", self.folder_count));
        fs::create_dir_all(&folder).unwrap();
        for file in &vol.files {
            write(&folder.join(file), "x");
        }
        let mounts = if vol.mounted { vec![[folder.to_str().unwrap().as_bytes(), &[0]].concat()] } else { Vec::new() };
        let interfaces = self.objects.get_mut(&object).unwrap();
        interfaces.insert(FILESYSTEM.into(), [("MountPoints".to_owned(), mounts.into())].into());
        self.folders.insert(object, folder);
    }

    fn set_table(&mut self, disk: &str, kind: &'static str, parts: Vec<OwnedObjectPath>) {
        let table = Properties::from([("Type".to_owned(), kind.into()), ("Partitions".to_owned(), parts.into())]);
        self.objects.get_mut(&block(disk)).unwrap().insert(TABLE.into(), table);
    }

    pub fn set(&mut self, object: &OwnedObjectPath, interface: &str, name: &str, value: Value<'static>) {
        self.objects.get_mut(object).unwrap().get_mut(interface).unwrap().insert(name.into(), value);
    }

    pub fn drive_of(&self, disk: &str) -> OwnedObjectPath {
        match &self.objects[&block(disk)][BLOCK]["Drive"] {
            Value::ObjectPath(path) => path.to_owned().into(),
            other => panic!("{other:?}"),
        }
    }

    /// Every object of a drive: the drive, the disk and its partitions.
    pub fn objects_of(&self, disk: &str) -> Vec<OwnedObjectPath> {
        let prefix = block(disk);
        let blocks = self.objects.keys().filter(|path| path.as_str().starts_with(prefix.as_str())).cloned();
        blocks.chain([self.drive_of(disk)]).collect()
    }

    /// Pulls a drive out. Everything about it is gone, and its volume too.
    pub fn pull(&mut self, disk: &str) {
        if !self.objects.contains_key(&block(disk)) {
            return;
        }
        for object in self.objects_of(disk) {
            let interfaces = self.objects.remove(&object).unwrap();
            self.signals.push((object.clone(), interfaces.into_keys().collect()));
            if let Some(folder) = self.folders.remove(&object) {
                let _ = fs::rename(&folder, folder.with_extension("pulled"));
            }
        }
        let folder = fs::canonicalize(self.sys(disk)).unwrap();
        fs::remove_file(self.sys(disk)).unwrap();
        fs::remove_dir_all(folder).unwrap();
    }

    fn drop_parts(&mut self, disk: &str) {
        let parts: Vec<_> = self.objects_of(disk).into_iter().filter(|o| self.objects[o].contains_key(PARTITION)).collect();
        for part in parts {
            self.objects.remove(&part);
            self.folders.remove(&part);
            fs::remove_dir_all(self.sys(disk).join(part.as_str().rsplit('/').next().unwrap())).unwrap();
        }
    }

    /// The folder of the first volume of a disk.
    pub fn folder(&self, disk: &str) -> PathBuf {
        self.folders[&block(&format!("{disk}1"))].clone()
    }

    fn mounts(&mut self, object: &OwnedObjectPath, folder: Option<&Path>) {
        let mounts: Vec<Vec<u8>> = folder.iter().map(|f| [f.to_str().unwrap().as_bytes(), &[0]].concat()).collect();
        self.set(object, FILESYSTEM, "MountPoints", mounts.into());
    }

    fn is_mounted(&self, object: &OwnedObjectPath) -> bool {
        matches!(&self.objects[object][FILESYSTEM]["MountPoints"], Value::Array(list) if !list.is_empty())
    }

    /// Does what UDisks2 would do.
    fn answer(&mut self, message: &Message) -> Result<Answer, &'static str> {
        const GONE: &str = "org.freedesktop.DBus.Error.UnknownObject";
        let header = message.header();
        let member = header.member().unwrap().to_string();
        let object: OwnedObjectPath = header.path().unwrap().to_owned().into();
        let index = self.count;
        self.count += 1;
        if let Some(mut hook) = self.hook.take() {
            hook(self, index, &member);
            self.hook = Some(hook);
        }
        let reads = ["GetManagedObjects", "Get", "Inhibit"].contains(&member.as_str());
        if !reads {
            self.calls.push(Call {
                object: object.to_string(),
                member: member.clone(),
                sent: match message.body().signature().to_string().as_str() {
                    "" => String::new(),
                    _ => format!("{:?}", message.body().deserialize::<zbus::zvariant::Structure<'_>>().unwrap()),
                },
                may_ask: message.primary_header().flags().contains(zbus::message::Flags::AllowInteractiveAuth),
            });
        }
        if let Some(error) = self.errors.get(member.as_str()) {
            return Err(error);
        }
        if member == "GetManagedObjects" {
            return Ok(Answer::Objects);
        }
        if member == "Inhibit" {
            let (read, write) = std::io::pipe().unwrap();
            self.inhibitor = Some(fs::File::from(StdFd::from(read)));
            return Ok(Answer::Handle(StdFd::from(write).into()));
        }
        if !self.objects.contains_key(&object) {
            return Err(GONE);
        }
        match member.as_str() {
            "Get" => {
                let (interface, name): (String, String) = message.body().deserialize().unwrap();
                Ok(Answer::Value(self.objects[&object][&interface][&name].try_clone().unwrap()))
            }
            "Mount" => {
                if self.is_mounted(&object) {
                    return Err("org.freedesktop.UDisks2.Error.AlreadyMounted");
                }
                let folder = self.folders[&object].clone();
                self.mounts(&object, Some(&folder));
                Ok(Answer::Text(folder.to_str().unwrap().to_owned()))
            }
            "Unmount" => {
                if !self.is_mounted(&object) {
                    return Err("org.freedesktop.UDisks2.Error.NotMounted");
                }
                self.mounts(&object, None);
                Ok(Answer::Nothing)
            }
            "Format" => {
                let disk = object.as_str().rsplit('/').next().unwrap().to_owned();
                self.drop_parts(&disk);
                self.set_table(&disk, "gpt", Vec::new());
                Ok(Answer::Nothing)
            }
            "CreatePartitionAndFormat" => {
                type Body = (u64, u64, String, String, HashMap<String, OwnedValue>, String, HashMap<String, OwnedValue>);
                let (offset, size, kind, _, options, system, _): Body = message.body().deserialize().unwrap();
                let disk = object.as_str().rsplit('/').next().unwrap().to_owned();
                let uuid = options.get("partition-uuid").map(|uuid| <&str>::try_from(uuid).unwrap().to_owned());
                let device = std::os::unix::fs::MetadataExt::dev(&fs::metadata(&self.media).unwrap());
                let drive = self.drive_of(&disk);
                let part = self.add_part(&disk, &drive, 1, device, offset, size, &kind, &uuid.unwrap());
                let vol = Vol { kind: "vfat", mounted: false, ..fat(&[]) };
                self.add_files(part.clone(), &vol);
                self.set(&part, BLOCK, "IdType", system.into());
                self.set(&part, BLOCK, "IdVersion", "FAT32".into());
                self.set_table(&disk, "gpt", vec![part.clone()]);
                for (interface, name, value) in std::mem::take(&mut self.made) {
                    self.set(&part, interface, name, value);
                }
                Ok(Answer::Object(self.made_elsewhere.take().unwrap_or(part)))
            }
            "CreatePartition" => {
                type Body = (u64, u64, String, String, HashMap<String, OwnedValue>);
                let (offset, size, kind, _, options): Body = message.body().deserialize().unwrap();
                let disk = object.as_str().rsplit('/').next().unwrap().to_owned();
                let uuid = <&str>::try_from(&options["partition-uuid"]).unwrap().to_owned();
                let drive = self.drive_of(&disk);
                let part = self.add_part(&disk, &drive, 2, rustix::fs::makedev(MAJOR, 200), offset, size, &kind, &uuid);
                self.set_table(&disk, "gpt", vec![block(&format!("{disk}1")), part.clone()]);
                // What was on the stick before must not matter.
                fs::write(self.area(&disk), vec![0xEE; usize::try_from(size).unwrap()]).unwrap();
                Ok(Answer::Object(part))
            }
            "OpenDevice" => {
                let (mode, _): (String, HashMap<String, OwnedValue>) = message.body().deserialize().unwrap();
                let name = object.as_str().rsplit('/').next().unwrap();
                let file = match (mode.as_str(), name.strip_suffix('2')) {
                    ("r", None) => fs::File::open("/dev/null"),
                    ("rw", Some(disk)) => fs::File::options().read(true).write(true).open(self.area(disk)),
                    other => panic!("{other:?}"),
                };
                Ok(Answer::Handle(StdFd::from(file.unwrap()).into()))
            }
            "PowerOff" => {
                let disk = self.objects.iter().find(|(_, i)| {
                    i.get(BLOCK).is_some_and(|b| b["Drive"] == Value::from(object.clone())) && !i.contains_key(PARTITION)
                });
                let name = disk.unwrap().0.as_str().rsplit('/').next().unwrap().to_owned();
                // The files stay, so that the tests can look at them.
                let folders = std::mem::take(&mut self.folders);
                self.pull(&name);
                self.folders = folders;
                Ok(Answer::Nothing)
            }
            "Eject" => Ok(Answer::Nothing),
            other => panic!("nobody may call {other}"),
        }
    }
}

pub fn drive_path(spec: &Spec) -> OwnedObjectPath {
    let name = format!("{}_{}_{}", spec.vendor, spec.model, spec.serial).replace([' ', '-'], "_");
    ObjectPath::try_from(format!("/org/freedesktop/UDisks2/drives/{name}")).unwrap().into()
}

enum Answer {
    Nothing,
    Objects,
    Text(String),
    Object(OwnedObjectPath),
    Value(Value<'static>),
    Handle(OwnedFd),
}

/// A bus that only this test can see.
struct Bus {
    child: Child,
    address: String,
}

impl Bus {
    fn start(folder: &Path) -> Self {
        let config = folder.join("bus.conf");
        let text = format!(
            "<busconfig><type>session</type><listen>unix:dir={}</listen><auth>EXTERNAL</auth>\
             <policy context=\"default\"><allow send_destination=\"*\"/><allow receive_sender=\"*\"/><allow own=\"*\"/></policy>\
             </busconfig>",
            folder.display()
        );
        write(&config, text);
        let mut child = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--print-address"])
            .stdout(Stdio::piped())
            // It complains about limits of the computer that make no difference here.
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut address = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut address).unwrap();
        // Never the bus of this computer.
        assert!(address.contains(folder.to_str().unwrap()), "{address}");
        Bus { child, address: address.trim().to_owned() }
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct Fake {
    world: Arc<Mutex<World>>,
    service: Mutex<Option<Connection>>,
    bus: Bus,
    // Last, so that it goes when nobody uses it any more.
    pub folder: TestFolder,
}

impl Fake {
    pub fn new() -> Self {
        let folder = TestFolder::new();
        let bus = Bus::start(&folder.0);
        let (root, media) = (folder.0.join("root"), folder.0.join("media"));
        fs::create_dir_all(root.join("sys/block")).unwrap();
        fs::create_dir_all(&media).unwrap();
        write(&root.join("sys/power/resume"), "0:0\n");
        write(&root.join("proc/swaps"), "Filename Type Size Used Priority\n");
        write(&root.join("proc/self/mountinfo"), format!("30 1 {MAJOR}:1 / / rw,relatime shared:1 - ext4 /dev/sda1 rw\n"));
        let world = World {
            objects: Objects::new(),
            calls: Vec::new(),
            count: 0,
            hook: None,
            errors: HashMap::new(),
            made: Vec::new(),
            made_elsewhere: None,
            root,
            media,
            folders: HashMap::new(),
            signals: Vec::new(),
            inhibitor: None,
            clock: 0,
            folder_count: 0,
        };
        let fake = Fake { world: Arc::new(Mutex::new(world)), service: Mutex::new(None), bus, folder };
        fake.restart();
        fake
    }

    /// The bus of the system ends, and nobody hears anything any more.
    pub fn hang_up(&self) {
        assert!(std::process::Command::new("kill").arg(self.bus.child.id().to_string()).status().unwrap().success());
    }

    /// Starts the service, or starts it again under a new number on the bus.
    pub fn restart(&self) {
        let mut service = self.service.lock().unwrap();
        if let Some(old) = service.take() {
            old.close().unwrap();
        }
        let connection = Builder::address(self.bus.address.as_str()).unwrap().build().unwrap();
        let messages = MessageIterator::from(&connection);
        let (world, to) = (Arc::clone(&self.world), connection.clone());
        std::thread::spawn(move || serve(messages, &world, &to));
        connection.request_name("org.freedesktop.UDisks2").unwrap();
        connection.request_name("org.freedesktop.login1").unwrap();
        *service = Some(connection);
    }

    pub fn world(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The code that is tested, on the private bus.
    pub fn drives(&self) -> UDisks {
        self.drives_with(Vec::new())
    }

    pub fn drives_with(&self, ours: Vec<PathBuf>) -> UDisks {
        let (root, media) = {
            let world = self.world();
            (world.root.clone(), world.media.clone())
        };
        let places = Places { root, media: vec![media], ours };
        UDisks::connect(|| Builder::address(self.bus.address.as_str()), places).unwrap()
    }

    pub fn plug(&self, spec: Spec) {
        let name = spec.name;
        let mut world = self.world();
        world.plug(spec);
        let service = self.service.lock().unwrap();
        for object in world.objects_of(name) {
            let news = (&object, &world.objects[&object]);
            let manager = "org.freedesktop.DBus.ObjectManager";
            let place = "/org/freedesktop/UDisks2";
            service.as_ref().unwrap().emit_signal(None::<&str>, place, manager, "InterfacesAdded", &news).unwrap();
        }
    }

    /// The members of all changing calls, in order.
    pub fn members(&self) -> Vec<String> {
        self.world().calls.iter().map(|call| call.member.clone()).collect()
    }

    /// Nobody holds the computer awake any more.
    pub fn may_sleep(&self) -> bool {
        let Some(mut read) = self.world().inhibitor.take() else { return true };
        rustix::fs::fcntl_setfl(&read, rustix::fs::OFlags::NONBLOCK).unwrap();
        // The message that brought the handle may hold it a moment longer.
        (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            read.read(&mut [0]).is_ok_and(|count| count == 0)
        })
    }
}

fn serve(messages: MessageIterator, world: &Mutex<World>, to: &Connection) {
    for message in messages {
        let Ok(message) = message else { return };
        if message.message_type() != Type::MethodCall {
            continue;
        }
        let mut world = world.lock().unwrap_or_else(PoisonError::into_inner);
        let answer = world.answer(&message);
        for (object, interfaces) in std::mem::take(&mut world.signals) {
            let manager = "org.freedesktop.DBus.ObjectManager";
            let _ = to.emit_signal(None::<&str>, "/org/freedesktop/UDisks2", manager, "InterfacesRemoved", &(object, interfaces));
        }
        let header = message.header();
        let _ = match answer {
            Ok(Answer::Nothing) => to.reply(&header, &()),
            Ok(Answer::Objects) => to.reply(&header, &world.objects),
            Ok(Answer::Text(text)) => to.reply(&header, &text),
            Ok(Answer::Object(object)) => to.reply(&header, &object),
            Ok(Answer::Value(value)) => to.reply(&header, &value),
            Ok(Answer::Handle(handle)) => to.reply(&header, &handle),
            Err(name) => to.reply_error(&header, name, &"/dev/sdb and a name of the person"),
        };
    }
}
