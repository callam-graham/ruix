//! Finding and loading kernel modules, from the index files kmod's depmod
//! writes (modules.dep, .alias, .softdep, .builtin) under
//! /lib/modules/<release>, and `options` and `blacklist` lines in
//! /etc/modprobe.d/*.conf.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::io;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

/// Module names treat `-` and `_` as the same.
fn plain(name: &str) -> String {
    name.replace('-', "_")
}

/// A module's name from its file's path: `kernel/fs/fat/vfat.ko` is `vfat`.
fn module_of(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    plain(file.split(".ko").next().unwrap_or(file))
}

/// Shell patterns as in modules.alias: `*`, `?` and `[...]`.
pub fn matches(pattern: &str, text: &str) -> bool {
    let (p, t) = (pattern.as_bytes(), text.as_bytes());
    let (mut i, mut j) = (0, 0);
    // Where to go on after the last `*`, should what follows not match.
    let mut back: Option<(usize, usize)> = None;
    loop {
        if i < p.len() && p[i] == b'*' {
            back = Some((i + 1, j));
            i += 1;
            continue;
        }
        if j == t.len() {
            return i == p.len();
        }
        if i < p.len()
            && let Some(next) = one(p, i, t[j])
        {
            i = next;
            j += 1;
            continue;
        }
        match back {
            Some((after, from)) => {
                back = Some((after, from + 1));
                (i, j) = (after, from + 1);
            }
            None => return false,
        }
    }
}

/// Match one byte at `p[i]`: where the pattern goes on, or `None`.
fn one(p: &[u8], i: usize, c: u8) -> Option<usize> {
    match p[i] {
        b'?' => Some(i + 1),
        b'[' => {
            let end = i + 1 + p[i + 1..].iter().position(|b| *b == b']')?;
            let set = &p[i + 1..end];
            let (not, set) = match set.first() {
                Some(b'!' | b'^') => (true, &set[1..]),
                _ => (false, set),
            };
            let mut found = false;
            let mut k = 0;
            while k < set.len() {
                if k + 2 < set.len() && set[k + 1] == b'-' {
                    found |= (set[k]..=set[k + 2]).contains(&c);
                    k += 3;
                } else {
                    found |= set[k] == c;
                    k += 1;
                }
            }
            (found != not).then_some(end + 1)
        }
        b if b == c => Some(i + 1),
        _ => None,
    }
}

#[derive(Default)]
pub struct Index {
    root: PathBuf,
    /// Each module's file and the files it depends on, nearest first.
    files: BTreeMap<String, (String, Vec<String>)>,
    /// Patterns and the modules they name, in the file's order.
    aliases: Vec<(String, String)>,
    /// Modules wanted before others, where present.
    before: BTreeMap<String, Vec<String>>,
    builtin: BTreeSet<String>,
    options: BTreeMap<String, String>,
    blacklist: BTreeSet<String>,
}

impl Index {
    pub fn read(root: &Path, configuration: &Path) -> io::Result<Index> {
        let mut index = Index {
            root: root.to_path_buf(),
            ..Default::default()
        };
        let optional = |name: &str| std::fs::read_to_string(root.join(name)).unwrap_or_default();
        for line in std::fs::read_to_string(root.join("modules.dep"))?.lines() {
            if let Some((file, needs)) = line.split_once(':') {
                let needs = needs.split_whitespace().map(str::to_owned).collect();
                index
                    .files
                    .insert(module_of(file), (file.to_owned(), needs));
            }
        }
        for line in optional("modules.alias").lines() {
            if let ["alias", pattern, module] = line.split_whitespace().collect::<Vec<_>>()[..] {
                index.aliases.push((pattern.to_owned(), plain(module)));
            }
        }
        for line in optional("modules.softdep").lines() {
            if let ["softdep", module, rest @ ..] = &line.split_whitespace().collect::<Vec<_>>()[..]
            {
                let wanted = rest
                    .iter()
                    .skip_while(|w| **w != "pre:")
                    .skip(1)
                    .take_while(|w| **w != "post:")
                    .map(|w| plain(w));
                index
                    .before
                    .entry(plain(module))
                    .or_default()
                    .extend(wanted);
            }
        }
        index.builtin = optional("modules.builtin").lines().map(module_of).collect();
        let mut files: Vec<PathBuf> = std::fs::read_dir(configuration)
            .map(|entries| entries.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        files.retain(|f| f.extension().is_some_and(|e| e == "conf"));
        files.sort();
        for file in files {
            for line in std::fs::read_to_string(&file)?.lines() {
                let line = line.split('#').next().unwrap_or("").trim();
                if let Some(module) = line.strip_prefix("blacklist ") {
                    index.blacklist.insert(plain(module.trim()));
                } else if let Some((module, options)) = line
                    .strip_prefix("options ")
                    .and_then(|l| l.trim().split_once(char::is_whitespace))
                {
                    let all = index.options.entry(plain(module)).or_default();
                    if !all.is_empty() {
                        all.push(' ');
                    }
                    all.push_str(options.trim());
                }
            }
        }
        Ok(index)
    }

    /// The modules `name` stands for: a module of that name, or those
    /// whose alias matches it (but no blacklisted ones). `None`: unknown.
    pub fn find(&self, name: &str) -> Option<Vec<String>> {
        let module = plain(name);
        if self.files.contains_key(&module) {
            return Some(vec![module]);
        }
        if self.builtin.contains(&module) {
            return Some(Vec::new());
        }
        let mut found: Vec<String> = Vec::new();
        for (pattern, module) in &self.aliases {
            // Aliases that are names (`fs-ext4`) may be asked for with
            // either sign.
            if (matches(pattern, name) || plain(pattern) == plain(name)) && !found.contains(module)
            {
                found.push(module.clone());
            }
        }
        if found.is_empty() {
            return None;
        }
        found.retain(|m| !self.blacklist.contains(m));
        Some(found)
    }

    /// The files to load for a module, in order, with their options.
    pub fn plan(&self, module: &str) -> Vec<(PathBuf, String)> {
        let mut order = Vec::new();
        self.visit(module, &mut BTreeSet::new(), &mut order);
        order
            .into_iter()
            .map(|file| {
                let options = self.options.get(&module_of(&file)).cloned();
                (self.root.join(&file), options.unwrap_or_default())
            })
            .collect()
    }

    fn visit(&self, module: &str, seen: &mut BTreeSet<String>, order: &mut Vec<String>) {
        if !seen.insert(module.to_owned()) {
            return;
        }
        let Some((file, needs)) = self.files.get(module) else {
            return; // built in, or a wanted module this kernel lacks
        };
        for before in self.before.get(module).into_iter().flatten() {
            self.visit(before, seen, order);
        }
        for need in needs.iter().rev() {
            self.visit(&module_of(need), seen, order);
        }
        order.push(file.clone());
    }

    /// Load a module and what it needs.
    pub fn load(&self, module: &str) -> Result<(), String> {
        for (file, options) in self.plan(module) {
            insert(&file, &options).map_err(|e| format!("{}: {e}", file.display()))?;
        }
        Ok(())
    }
}

/// Give one module file to the kernel; one loaded already is no error.
fn insert(file: &Path, options: &str) -> io::Result<()> {
    let open = std::fs::File::open(file)?;
    let options = CString::new(options)?;
    let result = unsafe {
        libc::syscall(
            libc::SYS_finit_module,
            open.as_raw_fd(),
            options.as_ptr(),
            0,
        )
    };
    if result == 0 {
        return Ok(());
    }
    match io::Error::last_os_error() {
        e if e.raw_os_error() == Some(libc::EEXIST) => Ok(()),
        e => Err(e),
    }
}

/// The index of the running kernel.
pub fn running() -> Result<Index, String> {
    let release = std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .map_err(|e| format!("kernel release: {e}"))?;
    let root = Path::new("/lib/modules").join(release.trim());
    Index::read(&root, Path::new("/etc/modprobe.d")).map_err(|e| format!("{}: {e}", root.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_match_as_in_a_shell() {
        for (pattern, text, expected) in [
            (
                "pci:v00008086d*sv*sd*bc03sc*i*",
                "pci:v00008086d00001234sv0sd0bc03sc00i00",
                true,
            ),
            (
                "pci:v00008086d*sv*sd*bc03sc*i*",
                "pci:v00008086d00001234sv0sd0bc02sc00i00",
                false,
            ),
            (
                "usb:v*p*d*dc*dsc*dp*ic03isc*ip*in*",
                "usb:v1p2d3dc4dsc5dp6ic03isc1ip2in0",
                true,
            ),
            ("a[0-3]b", "a2b", true),
            ("a[0-3]b", "a4b", false),
            ("a[!x]b", "axb", false),
            ("a?c*", "abc", true),
            ("*", "", true),
            ("a*b*c", "a-b-b-d", false),
            ("a[bc", "ab", false),
            ("", "a", false),
        ] {
            assert_eq!(matches(pattern, text), expected, "{pattern} {text}");
        }
    }

    fn index() -> (tempfile::TempDir, Index) {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            "modules.dep",
            "kernel/snd-hda-intel.ko: kernel/snd-pcm.ko kernel/snd.ko\nkernel/snd-pcm.ko: kernel/snd.ko\n\
             kernel/snd.ko:\nkernel/nouveau.ko: kernel/drm.ko\nkernel/drm.ko:\nkernel/crc.ko:\nkernel/btrfs.ko:\n",
        );
        write(
            "modules.alias",
            "# aliases\nalias pci:v*bc04* snd_hda_intel\nalias pci:v*bc03* nouveau\nalias fs-btrfs btrfs\n",
        );
        write(
            "modules.softdep",
            "softdep btrfs pre: crc missing-one post: snd\n",
        );
        write("modules.builtin", "kernel/fs/ext4/ext4.ko\n");
        write(
            "conf/local.conf",
            "# mine\nblacklist nouveau\noptions snd-hda-intel power_save=1\noptions snd-hda-intel index=0\n",
        );
        let index = Index::read(dir.path(), &dir.path().join("conf")).unwrap();
        (dir, index)
    }

    #[test]
    fn a_module_loads_after_what_it_needs() {
        let (dir, index) = index();
        let plan = |m| {
            let plan = index.plan(m).into_iter();
            plan.map(|(f, o)| {
                let file = f.strip_prefix(dir.path()).unwrap().to_owned();
                (file.to_str().unwrap().to_owned(), o)
            })
            .collect::<Vec<_>>()
        };
        let entry = |f: &str, o: &str| (f.to_owned(), o.to_owned());
        assert_eq!(
            plan("snd_hda_intel"),
            [
                entry("kernel/snd.ko", ""),
                entry("kernel/snd-pcm.ko", ""),
                entry("kernel/snd-hda-intel.ko", "power_save=1 index=0"),
            ]
        );
        assert_eq!(
            plan("btrfs"),
            [entry("kernel/crc.ko", ""), entry("kernel/btrfs.ko", "")]
        );
    }

    #[test]
    fn modules_are_found_by_name_and_alias() {
        let (_dir, index) = index();
        assert_eq!(index.find("snd-pcm").unwrap(), ["snd_pcm"]);
        assert_eq!(index.find("pci:v1bc04").unwrap(), ["snd_hda_intel"]);
        assert_eq!(index.find("fs-btrfs").unwrap(), ["btrfs"]);
        // Built in: nothing to load. Blacklisted: only by its own name.
        assert!(index.find("ext4").unwrap().is_empty());
        assert!(index.find("pci:v1bc03").unwrap().is_empty());
        assert_eq!(index.find("nouveau").unwrap(), ["nouveau"]);
        assert!(index.find("pci:v1bc99").is_none());
    }
}
