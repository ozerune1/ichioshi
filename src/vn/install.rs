//! Setting up a file from a store (a game's, or a patch's): archives
//! unpacked (zip, 7z and RAR here, a RAR's parts together; a RAR Ichioshi
//! can't read, with this computer's unrar, 7-Zip or bsdtar; one with a
//! password, with each password given in turn), installers
//! run silently into the folder (Inno Setup's and
//! NSIS's: on Windows by themselves, elsewhere under Wine or Proton), and a
//! game's program found in what it made (an archive or a disc image in
//! what it unpacked, with none: opened in turn). A patch goes into its
//! game's own folder, over its files.

use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use anyhow::{Context, Result, bail};

/// What a file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Zip,
    SevenZ,
    Rar,
    /// An Inno Setup installer.
    Inno,
    /// An NSIS installer.
    Nsis,
    /// Another Windows program (an installer of another kind, or the
    /// game itself).
    Exe,
    /// A disc image (ISO 9660 or UDF: an .iso), opened by this computer's
    /// 7-Zip or bsdtar.
    Disc,
    Other,
}

impl Form {
    pub fn installer(self) -> bool {
        matches!(self, Form::Inno | Form::Nsis | Form::Exe)
    }
}

/// What `path` is, by its first bytes (an installer by what's in it).
pub fn form_of(path: &Path) -> Result<Form> {
    let mut f = std::fs::File::open(path)?;
    let mut head = vec![0u8; 8];
    let n = f.read(&mut head)?;
    head.truncate(n);
    Ok(
        if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
            Form::Zip
        } else if head.starts_with(b"7z\xBC\xAF\x27\x1C") {
            Form::SevenZ
        } else if head.starts_with(b"Rar!\x1A\x07") {
            Form::Rar
        } else if head.starts_with(b"MZ") {
            // (Its first 32 MB: an installer says what made it near its start.)
            let mut body = Vec::new();
            std::fs::File::open(path)?
                .take(32 << 20)
                .read_to_end(&mut body)?;
            let has = |w: &[u8]| body.windows(w.len()).any(|x| x == w);
            if has(b"Inno Setup Setup Data") || has(b"Inno Setup Messages") {
                Form::Inno
            } else if has(b"NullsoftInst") || has(b"Nullsoft Install System") {
                Form::Nsis
            } else {
                Form::Exe
            }
        } else if disc_image(&mut f) {
            Form::Disc
        } else {
            Form::Other
        },
    )
}

/// Whether a file is a disc image: ISO 9660's "CD001" (or UDF's "BEA01")
/// where a disc's volume descriptors start, 32 KB in.
fn disc_image(f: &mut std::fs::File) -> bool {
    use std::io::{Seek, SeekFrom};
    let mut id = [0u8; 5];
    f.seek(SeekFrom::Start(0x8001)).is_ok()
        && f.read_exact(&mut id).is_ok()
        && (&id == b"CD001" || &id == b"BEA01")
}

/// A path in an archive, made safe to put under its folder (none: one that
/// would leave it).
fn inside(name: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in Path::new(&name.replace('\\', "/")).components() {
        match c {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// An archive's files into `into` (over what's there): one that wants a
/// password, opened with each of `passwords` in turn (a download site's:
/// its post's, then the site's own). One a password opened but that still
/// couldn't be unpacked (a part missing, damaged): that said, not that it
/// wants a password.
pub fn unpack(archive: &Path, into: &Path, passwords: &[String]) -> Result<()> {
    let plain = match unpack_as(archive, into, None) {
        Ok(()) => return Ok(()),
        Err(e) => e,
    };
    if passwords.is_empty() || !wants_password(&plain) {
        return Err(plain);
    }
    let mut opened = None;
    for p in passwords {
        match unpack_as(archive, into, Some(p)) {
            Ok(()) => return Ok(()),
            // (Not said: a password, even a posted one, isn't logged.)
            Err(e) => {
                tracing::info!("{}: with a password: {e:#}", archive.display());
                if opened.is_none() && !wants_password(&e) {
                    opened = Some(e);
                }
            }
        }
    }
    if let Some(e) = opened {
        return Err(e.context("the password worked, but the archive couldn't be unpacked"));
    }
    Err(plain.context(format!(
        "the archive needs a password, and {}",
        match passwords.len() {
            1 => "the one Ichioshi tried didn't work".to_owned(),
            n => format!("none of the {n} Ichioshi tried worked"),
        }
    )))
}

/// Whether unpacking failed for want of a password (or a wrong one).
fn wants_password(e: &anyhow::Error) -> bool {
    let said = format!("{e:#}").to_lowercase();
    said.contains("password") || said.contains("encrypt")
}

/// An archive's files into `into`, with a password or none.
fn unpack_as(archive: &Path, into: &Path, password: Option<&str>) -> Result<()> {
    std::fs::create_dir_all(into)?;
    let form = form_of(archive)?;
    let own = unpack_here(archive, into, form, password);
    match own {
        // (One with a password Ichioshi can't open itself (a zip's AES):
        // this computer's 7-Zip or bsdtar.)
        Err(e) if password.is_some() && form != Form::Rar && !cfg!(target_os = "android") => {
            with_tools(archive, into, password).map_err(|t| t.context(format!("{e:#}")))
        }
        other => other,
    }
}

/// An archive unpacked by Ichioshi itself (a RAR Ichioshi can't read: by
/// this computer's tools).
fn unpack_here(archive: &Path, into: &Path, form: Form, password: Option<&str>) -> Result<()> {
    match form {
        Form::Zip => {
            let mut zip = zip::ZipArchive::new(std::fs::File::open(archive)?)
                .context("couldn't read the zip")?;
            for i in 0..zip.len() {
                let mut entry = match password {
                    Some(p) => zip.by_index_decrypt(i, p.as_bytes())?,
                    None => zip.by_index(i)?,
                };
                let Some(name) = entry.name().ok().and_then(|n| inside(&n)) else {
                    continue;
                };
                let to = into.join(name);
                if entry.is_dir() {
                    std::fs::create_dir_all(&to)?;
                    continue;
                }
                if let Some(p) = to.parent() {
                    std::fs::create_dir_all(p)?;
                }
                let mut out = std::fs::File::create(&to)?;
                std::io::copy(&mut entry, &mut out)?;
                #[cfg(unix)]
                if let Some(mode) = entry.unix_mode() {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&to, std::fs::Permissions::from_mode(mode));
                }
            }
            Ok(())
        }
        Form::SevenZ => {
            let password = password.map_or_else(sevenz_rust2::Password::empty, Into::into);
            sevenz_rust2::decompress_with_extract_fn_and_password(
                std::fs::File::open(archive)?,
                into,
                password,
                |entry, reader, _| {
                    let Some(name) = inside(entry.name()) else {
                        return Ok(true);
                    };
                    let to = into.join(name);
                    if entry.is_directory() {
                        std::fs::create_dir_all(&to)?;
                        return Ok(true);
                    }
                    if let Some(p) = to.parent() {
                        std::fs::create_dir_all(p)?;
                    }
                    let mut out = std::fs::File::create(&to)?;
                    std::io::copy(reader, &mut out)?;
                    Ok(true)
                },
            )
            .context("couldn't read the 7z")
        }
        Form::Rar => unrar(archive, into, password),
        Form::Disc => with_tools(archive, into, None)
            .context("couldn't open the disc image (this needs 7-Zip or bsdtar)"),
        _ => bail!("this isn't an archive"),
    }
}

/// A RAR archive (its first part: the rest beside it) unpacked: by
/// Ichioshi itself (rars), else on a computer by its unrar, 7-Zip or
/// bsdtar.
fn unrar(archive: &Path, into: &Path, password: Option<&str>) -> Result<()> {
    let own = match unrar_here(archive, into, password) {
        Ok(()) => return Ok(()),
        Err(e) => e,
    };
    if cfg!(target_os = "android") {
        return Err(own.context("couldn't unpack the RAR archive"));
    }
    tracing::warn!("unpacking a RAR here: {own:#}; trying this computer's tools");
    with_tools(archive, into, password).map_err(|e| e.context(format!("{own:#}")))
}

/// How a RAR archive is read: its password, if it has one.
fn rar_options(password: Option<&str>) -> rars::ArchiveReadOptions<'_> {
    rars::ArchiveReadOptions::with_optional_password(password.map(str::as_bytes))
}

/// A RAR archive's parts: it, and (when it's the first of a set) the rest
/// beside it, named either way RAR names them (".part2.rar", or ".r00").
fn rar_volumes(archive: &Path, password: Option<&str>) -> Result<Vec<rars::Archive>> {
    let read = |p: &Path| rars::ArchiveReader::read_path_with_options(p, rar_options(password));
    let first = read(archive).context("couldn't read the RAR archive")?;
    if !first.is_volume() {
        return Ok(vec![first]);
    }
    if let Some(i) = first.volume_index().filter(|i| *i > 0) {
        bail!(
            "this is part {} of a multi-part archive; choose the first part instead",
            i + 1
        );
    }
    let width = rars::volume_name::part_width(archive);
    let mut all = vec![first];
    for i in 1..1000 {
        let next = match width {
            Some(w) => rars::volume_name::part_style(archive, i, w),
            None => rars::volume_name::old_style(archive, i),
        };
        let Some(next) = next.filter(|p| p.is_file()) else {
            break;
        };
        all.push(
            read(&next).with_context(|| format!("couldn't read part {} of the archive", i + 1))?,
        );
    }
    Ok(all)
}

/// A game's RAR parts named as RAR names them ("x.part1.rar", "x.part2.rar"…),
/// when a file host's names didn't say so ("download", "download (2)"): each
/// RAR file's headers read (opened with one of `passwords` if they're
/// hidden), and the parts of a set, numbered 1 to n with none missing or
/// twice, renamed after its first. Anything else is left as it came.
pub fn name_rar_parts(files: Vec<PathBuf>, passwords: &[String]) -> Vec<PathBuf> {
    let mut parts: Vec<(u64, PathBuf)> = Vec::new();
    for f in &files {
        if form_of(f).ok() != Some(Form::Rar) {
            continue;
        }
        let tries = std::iter::once(None).chain(passwords.iter().map(|p| Some(p.as_str())));
        let read = tries
            .map(|p| rars::ArchiveReader::read_path_with_options(f, rar_options(p)))
            .find_map(Result::ok);
        if let Some(a) = read.filter(rars::Archive::is_volume)
            && let Some(i) = a.volume_index()
        {
            parts.push((i, f.clone()));
        }
    }
    parts.sort();
    let whole = parts.len() >= 2 && parts.iter().enumerate().all(|(n, (i, _))| *i == n as u64);
    // (Named as a set already: as they are.)
    let named = |p: &PathBuf| crate::vn::free_sites::part_of(p).0;
    if !whole || parts.iter().all(|(_, p)| named(p) == named(&parts[0].1)) {
        return files;
    }
    let first = &parts[0].1;
    let stem =
        (first.file_stem()).map_or_else(|| "game".into(), |s| s.to_string_lossy().into_owned());
    // ("x.part1": "x".)
    let stem = match stem.to_ascii_lowercase().rfind(".part") {
        Some(at) if at + 5 < stem.len() && stem[at + 5..].chars().all(|c| c.is_ascii_digit()) => {
            stem[..at].to_owned()
        }
        _ => stem,
    };
    let width = parts.len().to_string().len();
    let map: Vec<(PathBuf, PathBuf)> = (parts.iter().enumerate())
        .map(|(n, (_, from))| {
            let to = from.with_file_name(format!("{stem}.part{:0width$}.rar", n + 1));
            (from.clone(), to)
        })
        .collect();
    // (Through names of their own first, one's new name being another's
    // old one; any not moved, all put back.)
    let via = |n: usize, from: &Path| from.with_file_name(format!(".ichioshi-part-{n}"));
    let mut moved = 0;
    for (n, (from, _)) in map.iter().enumerate() {
        if std::fs::rename(from, via(n, from)).is_err() {
            break;
        }
        moved += 1;
    }
    if moved < map.len() || map.iter().any(|(_, to)| to.exists()) {
        for (n, (from, _)) in map.iter().enumerate().take(moved) {
            let _ = std::fs::rename(via(n, from), from);
        }
        return files;
    }
    for (n, (from, to)) in map.iter().enumerate() {
        let _ = std::fs::rename(via(n, from), to);
    }
    files
        .into_iter()
        .map(|f| {
            (map.iter())
                .find(|(from, _)| *from == f)
                .map_or(f, |(_, to)| to.clone())
        })
        .collect()
}

/// A RAR archive unpacked by Ichioshi itself (rars: RAR 1.3 to 5, a set's
/// parts together, legacy (Japanese, Chinese…) names read as they were
/// written), over what's there, every file kept inside `into`.
///
/// Each file is written straight where it goes, as a zip's and a 7z's
/// are, and nothing else is asked of the storage. Not by rars' own
/// unpacking into a folder: that writes each file in a hidden folder of
/// its own, moves it into place, then gives it the archive's dates and
/// permissions, and the phone's shared storage (the Ichioshi folder) refuses
/// some of that: "Permission denied", and nothing set up. A game needs
/// none of it (a file the archive calls read-only would only stop a patch
/// going over it), and the folder it's unpacked into is a new one, thrown
/// away if it fails.
fn unrar_here(archive: &Path, into: &Path, password: Option<&str>) -> Result<()> {
    let volumes = rar_volumes(archive, password)?;
    let family = volumes[0].family();
    let names = rars::detect_volume_legacy_name_encoding(&volumes);
    // (Where a member goes: none, a name that leads nowhere, passed over.)
    let place = |meta: &rars::ExtractedEntryMeta| -> rars::Result<Option<(PathBuf, PathBuf)>> {
        let Some(rel) = rar_member_path(meta, family, names)? else {
            return Ok(None);
        };
        let to = rars::filename::checked_output_path(into, &rel)?;
        Ok(Some((rel, to)))
    };
    // (An error that says which file.)
    let at = |path: &Path| {
        let path = path.to_owned();
        move |e: std::io::Error| std::io::Error::new(e.kind(), format!("{}: {e}", path.display()))
    };
    // (The first of a set alone: perhaps all there is, perhaps not.)
    let alone = volumes.len() == 1 && volumes[0].is_volume();
    rars::extract_volumes_with_links(
        &volumes,
        rar_options(password),
        |meta| {
            let sink = || -> Box<dyn std::io::Write> { Box::new(std::io::sink()) };
            let Some((_, to)) = place(meta)? else {
                return Ok(sink());
            };
            if meta.is_directory {
                std::fs::create_dir_all(&to).map_err(at(&to))?;
                return Ok(sink());
            }
            if let Some(p) = to.parent() {
                std::fs::create_dir_all(p).map_err(at(p))?;
            }
            let file = std::fs::File::create(&to).map_err(at(&to))?;
            Ok(Box::new(std::io::BufWriter::with_capacity(1 << 20, file)))
        },
        |meta, link| {
            // (A file the archive keeps once for two names: copied from the
            // one written already. Links: left out, as rars' own unpacking
            // leaves those that lead outside, and a phone's storage can't
            // hold them.)
            if !matches!(
                link,
                rars::ExtractedLink::HardLink { .. } | rars::ExtractedLink::FileCopy { .. }
            ) {
                tracing::info!("{}: a link, left out", String::from_utf8_lossy(&meta.name));
                return Ok(());
            }
            let Some((rel, to)) = place(meta)? else {
                return Ok(());
            };
            let Some(from) =
                rars::output_links::link_target(into, &rel, meta, link, family, false)?
            else {
                return Ok(());
            };
            let from = rars::filename::checked_output_path(into, &from)?;
            if let Some(p) = to.parent() {
                std::fs::create_dir_all(p).map_err(at(p))?;
            }
            let mut input = std::fs::File::open(&from).map_err(at(&from))?;
            let mut output = std::fs::File::create(&to).map_err(at(&to))?;
            std::io::copy(&mut input, &mut output).map_err(at(&to))?;
            Ok(())
        },
    )
    .context("couldn't unpack the RAR archive")
    .map_err(|e| {
        if alone {
            e.context(
                "this is the first part of a multi-part archive, and the other parts weren't next \
                 to it",
            )
        } else {
            e
        }
    })
}

/// Where a RAR's member goes, under the folder it's unpacked into, as rars
/// itself puts it: RAR 5's names split at "/" alone (a backslash in a name
/// made on Windows: "_"), older ones' at "\\" too, and read in the legacy
/// encoding they were written in; a name that would leave the folder made
/// to stay in it. None: one that leads nowhere.
fn rar_member_path(
    meta: &rars::ExtractedEntryMeta,
    family: rars::ArchiveFamily,
    names: Option<rars::filename::LegacyNameEncoding>,
) -> rars::Result<Option<PathBuf>> {
    let rules = rars::filename::NameRules::host();
    if family == rars::ArchiveFamily::Rar50Plus {
        let unix = meta.attr_source == rars::AttrSource::Unix;
        let name = rars::output_links::rar50_native_name(&meta.name, unix);
        return rars::filename::output_relative_path(&name, false, meta.is_directory, rules);
    }
    let name = rars::filename::decoded_name(&meta.name, meta.name_is_unicode, names)?;
    rars::filename::output_relative_path(&name, true, meta.is_directory, rules)
}

/// An archive (a RAR, or one with a password) unpacked by this computer's
/// unrar, 7-Zip or bsdtar (with its password; none: never asked for one).
fn with_tools(archive: &Path, into: &Path, password: Option<&str>) -> Result<()> {
    let dest = |p: &str| format!("{p}{}", into.display());
    // (7-Zip and unrar take it as "-p<password>"; "-p-"/"-p": none, not asked.)
    let p = format!("-p{}", password.unwrap_or("-"));
    let p7 = format!("-p{}", password.unwrap_or(""));
    let mut tar = vec![
        "-xf".to_owned(),
        archive.display().to_string(),
        "-C".into(),
        into.display().to_string(),
    ];
    if let Some(pw) = password {
        tar.extend(["--passphrase".into(), pw.to_owned()]);
    }
    let rar = form_of(archive).is_ok_and(|f| f == Form::Rar);
    let tries: Vec<(&str, Vec<String>)> = vec![
        (
            "unrar",
            vec![
                "x".into(),
                "-o+".into(),
                "-y".into(),
                p,
                archive.display().to_string(),
                format!("{}/", into.display()),
            ],
        ),
        (
            "7z",
            vec![
                "x".into(),
                "-y".into(),
                p7.clone(),
                dest("-o"),
                archive.display().to_string(),
            ],
        ),
        (
            "7zz",
            vec![
                "x".into(),
                "-y".into(),
                p7,
                dest("-o"),
                archive.display().to_string(),
            ],
        ),
        ("bsdtar", tar.clone()),
        // (Windows' own tar is bsdtar.)
        ("tar", tar),
    ];
    let mut tried = false;
    for (program, args) in tries {
        if (program == "tar" && !cfg!(windows)) || (program == "unrar" && !rar) {
            continue;
        }
        let mut c = Command::new(program);
        c.args(&args);
        quiet(&mut c);
        match c.output() {
            Ok(o) if o.status.success() => return Ok(()),
            Ok(_) => tried = true,
            Err(_) => {}
        }
    }
    match (tried, rar) {
        (true, true) => bail!("the tools on this computer couldn't unpack the RAR archive"),
        (true, false) => bail!("the tools on this computer couldn't unpack it"),
        (false, true) => bail!("unpacking RAR archives needs unrar or 7-Zip on this computer"),
        (false, false) => bail!("unpacking it needs 7-Zip on this computer"),
    }
}

/// No console window for a program started on Windows.
fn quiet(c: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = c;
}

/// How a Windows program is started here: by itself (on Windows), or
/// under Wine or Proton (`command` makes it: the program; it adds the
/// prefix's settings).
pub enum Starts<'a> {
    Itself,
    Under(&'a dyn Fn(&Path) -> Result<Command>),
}

/// A folder as a Windows program sees it (under Wine: on its Z: drive).
pub fn windows_path(dir: &Path, starts: &Starts) -> String {
    match starts {
        Starts::Itself => dir.display().to_string(),
        Starts::Under(_) => format!("Z:{}", dir.display().to_string().replace('/', "\\")),
    }
}

/// An installer's arguments to install silently into `dir` (its kind's;
/// another kind's: none, it's run as it is).
pub fn silent_args(form: Form, dir: &str) -> Vec<String> {
    match form {
        Form::Inno => vec![
            "/VERYSILENT".into(),
            "/SUPPRESSMSGBOXES".into(),
            "/NORESTART".into(),
            "/SP-".into(),
            "/NOICONS".into(),
            format!("/DIR={dir}"),
        ],
        // (NSIS's folder: last, and not quoted.)
        Form::Nsis => vec!["/S".into(), format!("/D={dir}")],
        _ => Vec::new(),
    }
}

/// An installer run into `dir` (silently, for Inno Setup's and NSIS's;
/// another kind shows its own windows, its folder picked there).
pub fn run_installer(installer: &Path, dir: &Path, starts: &Starts) -> Result<()> {
    if cfg!(target_os = "android") {
        bail!(
            "installers can't be run on the phone yet; install it on a computer, or use an archive \
             instead"
        );
    }
    let form = form_of(installer)?;
    std::fs::create_dir_all(dir)?;
    let args = silent_args(form, &windows_path(dir, starts));
    let mut c = match starts {
        Starts::Itself => Command::new(installer),
        Starts::Under(make) => make(installer)?,
    };
    c.args(&args);
    let status = c.status().context("the installer didn't start")?;
    if !status.success() {
        bail!("the installer stopped ({status})");
    }
    Ok(())
}

/// A downloaded file set up in `dir`: unpacked (its archive opened with one
/// of `passwords` if it has one), or installed (an archive's one
/// installer, when that's all it holds, run in turn).
pub fn set_up(file: &Path, dir: &Path, starts: &Starts, passwords: &[String]) -> Result<()> {
    let form = form_of(file)?;
    if form.installer() {
        return run_installer(file, dir, starts);
    }
    if form == Form::Other {
        bail!("the file isn't an archive or installer Ichioshi supports");
    }
    let unpacked = dir.with_extension("unpacking");
    let _ = std::fs::remove_dir_all(&unpacked);
    unpack(file, &unpacked, passwords)?;
    let root = wrapper_free(&unpacked, None);
    // (An archive of an installer: it's run.)
    let files = files_in(&root);
    let installers: Vec<&PathBuf> = (files.iter())
        .filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
        .filter(|f| form_of(f).is_ok_and(|k| matches!(k, Form::Inno | Form::Nsis)))
        .collect();
    let result = if let [only] = installers.as_slice()
        && files.len() <= 3
    {
        run_installer(only, dir, starts)
    } else {
        move_over(&root, dir)
    };
    let _ = std::fs::remove_dir_all(&unpacked);
    result
}

/// A patch's file put in its game's folder (`game`): an archive's files
/// over the game's (the folder they're wrapped in left out; opened with
/// one of `passwords` if it has one); an installer run into it.
pub fn patch(file: &Path, game: &Path, starts: &Starts, passwords: &[String]) -> Result<()> {
    let form = form_of(file)?;
    if form.installer() {
        return run_installer(file, game, starts);
    }
    if form == Form::Other {
        bail!("the patch's file isn't an archive or installer Ichioshi supports");
    }
    let unpacked = game.with_extension("patching");
    let _ = std::fs::remove_dir_all(&unpacked);
    unpack(file, &unpacked, passwords)?;
    let root = wrapper_free(&unpacked, Some(game));
    let files = files_in(&root);
    let installers: Vec<&PathBuf> = (files.iter())
        .filter(|f| form_of(f).is_ok_and(|k| matches!(k, Form::Inno | Form::Nsis)))
        .collect();
    let result = if let [only] = installers.as_slice() {
        run_installer(only, game, starts)
    } else {
        // (What an earlier Ichioshi put in whole, its installer and
        // readmes too: not the game's.)
        let leftovers: Vec<PathBuf> = (std::fs::read_dir(&root).into_iter().flatten().flatten())
            .map(|e| e.path())
            .filter(|e| e.file_name().is_some_and(|n| same(e, &game.join(n))))
            .collect();
        let from = payload(&root, game, &leftovers);
        if from != root {
            for e in &leftovers {
                let Some(n) = e.file_name() else { continue };
                let there = game.join(n);
                tracing::info!(
                    "{} left over from an earlier patch: removed",
                    there.display()
                );
                let _ = if there.is_dir() {
                    std::fs::remove_dir_all(&there)
                } else {
                    std::fs::remove_file(&there)
                };
            }
        }
        // (A Kirikiri patch, .xp3 files: where Kirikiri reads them, beside
        // the game's program. Laid out as the game is ("data/x.xp3"): as
        // it is. At its top: beside the program. In a folder of its own
        // ("Lamp Patch/" with unencrypted.xp3, version.dll, unencrypted/):
        // that folder's contents beside the program.)
        match folder_with(&from, "xp3") {
            Some(xp3s) => {
                let rel = xp3s
                    .strip_prefix(&from)
                    .map(Path::to_owned)
                    .unwrap_or_default();
                // (That folder put in whole by an earlier Ichioshi: a copy
                // of it, not the game's; taken out.)
                let there = game.join(&rel);
                if !rel.as_os_str().is_empty() && there.is_dir() && same(&xp3s, &there) {
                    tracing::info!(
                        "{} left over from an earlier patch: removed",
                        there.display()
                    );
                    let _ = std::fs::remove_dir_all(&there);
                }
                if rel.as_os_str().is_empty() {
                    move_over(&from, &kirikiri_home(game))
                } else if there.is_dir() {
                    move_over(&from, game)
                } else {
                    move_over(&xp3s, &kirikiri_home(game))
                }
            }
            None => move_over(&from, game),
        }
    };
    let _ = std::fs::remove_dir_all(&unpacked);
    result
}

/// The folder nearest the top of `root` (it, or one down to three) with
/// files of this extension in it.
fn folder_with(root: &Path, ext: &str) -> Option<PathBuf> {
    let has = |d: &Path| {
        (std::fs::read_dir(d).into_iter().flatten().flatten()).any(|e| {
            let p = e.path();
            p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case(ext))
        })
    };
    let mut level = vec![root.to_owned()];
    for _ in 0..4 {
        let mut found: Vec<PathBuf> = level.iter().filter(|d| has(d)).cloned().collect();
        found.sort();
        if let Some(d) = found.into_iter().next() {
            return Some(d);
        }
        level = (level.iter())
            .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
    }
    None
}

/// Where a Kirikiri game reads its .xp3 files: its program's folder, else
/// the folder of its own (data.xp3), else its top.
fn kirikiri_home(game: &Path) -> PathBuf {
    guess_exe(game, "")
        .and_then(|exe| Some(game.join(exe.parent()?)))
        .or_else(|| folder_with(game, "xp3"))
        .unwrap_or_else(|| game.to_owned())
}

/// Where a patch's files are in its unpacked archive (past its wrapper):
/// its top; or, when a folder in it (one or two down) has more of the
/// game's names (its folders' and files'), that folder: a patch packaged
/// with an installer of its own and readmes beside its files, those in
/// "InstallData" ("plugin", "patch.xp3"…). Never one of the game's own
/// folders (what's in its "plugin" goes in its "plugin"). `leftovers`: the
/// archive's top's things already in the game, not counted as the game's.
fn payload(root: &Path, game: &Path, leftovers: &[PathBuf]) -> PathBuf {
    let names = |d: &Path| -> Vec<String> {
        (std::fs::read_dir(d).into_iter().flatten().flatten())
            .map(|e| e.file_name().to_string_lossy().to_lowercase())
            .collect()
    };
    let left: Vec<String> = (leftovers.iter())
        .filter_map(|l| l.file_name())
        .map(|n| n.to_string_lossy().to_lowercase())
        .collect();
    let game_names: std::collections::HashSet<String> = (names(game).into_iter())
        .filter(|n| !left.contains(n))
        .collect();
    if game_names.is_empty() {
        return root.to_owned();
    }
    let score = |d: &Path| names(d).iter().filter(|n| game_names.contains(*n)).count();
    let mut best = (score(root), root.to_owned());
    let subdirs = |d: &Path| -> Vec<PathBuf> {
        (std::fs::read_dir(d).into_iter().flatten().flatten())
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect()
    };
    let mut todo: Vec<(PathBuf, u32)> = subdirs(root).into_iter().map(|d| (d, 1)).collect();
    while let Some((d, depth)) = todo.pop() {
        let own = d.file_name().map(|n| n.to_string_lossy().to_lowercase());
        if own.is_some_and(|n| game_names.contains(&n)) {
            continue;
        }
        let s = score(&d);
        if s > best.0 {
            best = (s, d.clone());
        }
        if depth < 2 {
            todo.extend(subdirs(&d).into_iter().map(|c| (c, depth + 1)));
        }
    }
    best.1
}

/// Whether `there` is a copy of `here`: a file of the same bytes (the same
/// size, past 64 MB), or a folder of copies, nothing more.
fn same(here: &Path, there: &Path) -> bool {
    if here.is_dir() {
        if !there.is_dir() {
            return false;
        }
        let list = |d: &Path| -> Vec<std::ffi::OsString> {
            let mut v: Vec<_> = (std::fs::read_dir(d).into_iter().flatten().flatten())
                .map(|e| e.file_name())
                .collect();
            v.sort();
            v
        };
        let (a, b) = (list(here), list(there));
        return a == b && a.iter().all(|n| same(&here.join(n), &there.join(n)));
    }
    let (Ok(a), Ok(b)) = (std::fs::metadata(here), std::fs::metadata(there)) else {
        return false;
    };
    if !b.is_file() || a.len() != b.len() {
        return false;
    }
    a.len() > 64 << 20 || std::fs::read(here).ok() == std::fs::read(there).ok()
}

/// Where an unpacked archive's files start: past folders it's wrapped in
/// (a folder alone at its top). For a patch (`game`: its game's folder),
/// only one that's a wrapper: what's in it is the game's (a name its top
/// has), or it's named as a package ("… Patch", "18+", "fix", "update",
/// "dlc", "steam"); not one of the game's own folders, or a new folder of
/// its (its "voices").
fn wrapper_free(root: &Path, game: Option<&Path>) -> PathBuf {
    const PACKAGE: &[&str] = &[
        "patch", "18", "fix", "update", "dlc", "steam", "mod", "restor",
    ];
    let mut at = root.to_owned();
    for _ in 0..4 {
        let entries: Vec<PathBuf> = std::fs::read_dir(&at)
            .map(|d| d.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        let [only] = entries.as_slice() else {
            break;
        };
        if !only.is_dir() {
            break;
        }
        let name = only.file_name().unwrap_or_default();
        if let Some(g) = game {
            if g.join(name).is_dir() {
                break;
            }
            let inside_is_games = std::fs::read_dir(only)
                .into_iter()
                .flatten()
                .flatten()
                .any(|e| g.join(e.file_name()).exists());
            let lower = name.to_string_lossy().to_lowercase();
            if !inside_is_games && !PACKAGE.iter().any(|w| lower.contains(w)) {
                break;
            }
        }
        at = only.clone();
    }
    at
}

/// The files under `dir` (all the way down).
fn files_in(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_owned()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// `from`'s files moved into `to` (over what's there).
fn move_over(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)?.flatten() {
        let src = e.path();
        let dst = to.join(e.file_name());
        if src.is_dir() {
            if dst.is_file() {
                std::fs::remove_file(&dst)?;
            }
            move_over(&src, &dst)?;
        } else {
            if dst.is_dir() {
                std::fs::remove_dir_all(&dst)?;
            }
            if std::fs::rename(&src, &dst).is_err() {
                std::fs::copy(&src, &dst)
                    .with_context(|| format!("couldn't put {} in place", dst.display()))?;
            }
        }
    }
    Ok(())
}

/// How far down a game's program may be, in the folder it's set up in
/// (its file counted): past a download site's folder and a release's own.
const DEEPEST: usize = 6;

/// Why a Windows program (`rel`, in a game's folder) isn't taken for the
/// game's: an uninstaller's, a setup's or a helper's name, or too far
/// down. None: it may be the game's.
fn passed_over(rel: &Path) -> Option<&'static str> {
    const NOT: &[&str] = &[
        "unins",
        "setup",
        "install",
        "config",
        "crash",
        "redist",
        "vcredist",
        "dxsetup",
        "dxwebsetup",
        "directx",
        "patch",
        "update",
        "launcher_helper",
        "notification_helper",
        "7z",
        "unity",
        "uninstall",
        "dotnet",
        "vc_",
        "oalinst",
        "physx",
        // (SoftDenchi's runtime, a copy protection's, which its release's
        // installer installs: see protection_in.)
        "softdenchi",
        "sdrt",
    ];
    let stem = rel
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if NOT.iter().any(|n| stem.contains(n)) {
        return Some("a setup's or a helper's name");
    }
    // (A release's crack: a program to put over the installed game's, not
    // one that starts the game where it is, its data not beside it.)
    if in_crack_folder(rel) {
        return Some("in a crack's folder");
    }
    if rel.components().count() > DEEPEST {
        return Some("too far down");
    }
    None
}

/// Whether a program (`rel`, in a game's folder) is in a crack's folder.
pub fn in_crack_folder(rel: &Path) -> bool {
    (rel.parent().into_iter())
        .flat_map(Path::components)
        .any(|c| crack_folder(&c.as_os_str().to_string_lossy()))
}

/// Whether a folder's name says it holds a crack ("Crack", "NoDVD").
fn crack_folder(name: &str) -> bool {
    const CRACK: &[&str] = &["crack", "cracked", "crackfix", "nodvd", "nocd"];
    (name.split(|c: char| !c.is_alphanumeric())).any(|w| CRACK.contains(&w.to_lowercase().as_str()))
}

/// Whether a Windows program's name (`stem`, lowercased) says it installs
/// ("lamp setup", "install"): not an uninstaller's, nor DirectX's or a
/// runtime's.
fn installer_named(stem: &str) -> bool {
    const PARTS: &[&str] = &[
        "unins",
        "redist",
        "dxsetup",
        "dxwebsetup",
        "directx",
        "dotnet",
        "vc_",
        "oalinst",
        "physx",
    ];
    (stem.contains("setup") || stem.contains("install")) && !PARTS.iter().any(|p| stem.contains(p))
}

/// Where a release's installer is told to install its game, in the
/// game's folder (when it can be told: Inno Setup's and NSIS's).
pub const INSTALLED: &str = "Installed";

/// A release of the game's installer, not of the game installed: a
/// Windows program at its folder's top named as a setup ("Lamp
/// Setup.exe", "install.exe") or made by Inno Setup or NSIS, and no other
/// program there to start the game (what's further down being the
/// installer's data's, or a crack's). Its installer (relative to `dir`):
/// the one named like the game, else the biggest.
pub fn release_installer(dir: &Path, title: &str) -> Option<PathBuf> {
    let top: Vec<PathBuf> = (std::fs::read_dir(dir).into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
        .collect();
    let stem = |p: &Path| {
        p.file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    };
    let (installers, others): (Vec<PathBuf>, Vec<PathBuf>) = top.into_iter().partition(|p| {
        let s = stem(p);
        installer_named(&s)
            || (!s.starts_with("unins")
                && form_of(p).is_ok_and(|k| matches!(k, Form::Inno | Form::Nsis)))
    });
    if installers.is_empty() {
        return None;
    }
    // (The game's own program beside it, or its launcher: it's installed.)
    let game_at_top = (others.iter())
        .filter_map(|p| p.strip_prefix(dir).ok())
        .any(|rel| passed_over(rel).is_none());
    if game_at_top || renpy_launcher(dir).is_some() || release_launcher(dir).is_some() {
        return None;
    }
    let wanted = squeeze(title);
    (installers.into_iter())
        .max_by_key(|p| {
            let s = squeeze(&stem(p));
            let core = s.trim_end_matches("setup").trim_end_matches("install");
            let named = !wanted.is_empty()
                && !core.is_empty()
                && (s.contains(&wanted) || wanted.contains(core));
            (named, p.metadata().map(|m| m.len()).unwrap_or(0))
        })
        .and_then(|p| p.strip_prefix(dir).ok().map(Path::to_owned))
}

/// A copy protection a release's game carries that doesn't run under
/// Wine (as Windows games run on the phone, on Linux and on a Mac), when
/// its files show one: SoftDenchi, a Japanese store's, whose runtime its
/// installer installs ("sdrt5030_x64.exe"). Seen by its files' names, or
/// named in its programs (a self-extracting archive's files' names are in
/// it as they are; its window's title, "SoftDenchi Runtime Program").
/// A crack's folder is left out: a crack is what such a release has to get
/// past it, which Ichioshi doesn't do.
pub fn protection_in(dir: &Path) -> Option<&'static str> {
    const SOFTDENCHI: &str = "SoftDenchi";
    // ("ソフト電池", its Japanese name, as programs keep it: UTF-16,
    // Shift-JIS, UTF-8.)
    static MARKS: std::sync::LazyLock<regex::bytes::Regex> = std::sync::LazyLock::new(|| {
        regex::bytes::Regex::new(concat!(
            r"(?i-u:softdenchi|s\x00o\x00f\x00t\x00d\x00e\x00n\x00c\x00h\x00i\x00",
            r"|sdrt[0-9]|s\x00d\x00r\x00t\x00[0-9]\x00)",
            r"|(?-u:\xBD\x30\xD5\x30\xC8\x30\xFB\x96\x60\x6C",
            r"|\x83\x5C\x83\x74\x83\x67\x93\x64\x92\x72",
            r"|\xE3\x82\xBD\xE3\x83\x95\xE3\x83\x88\xE9\x9B\xBB\xE6\xB1\xA0)",
        ))
        .expect("the marks' pattern")
    });
    const READ: &[&str] = &["exe", "dll", "bat", "cmd", "ini", "inf"];
    const LARGEST: u64 = 256 << 20;
    let files = (files_in(dir).into_iter())
        .filter(|f| f.strip_prefix(dir).is_ok_and(|rel| !crack_path(rel)));
    for f in files {
        let rel = f.strip_prefix(dir).unwrap_or(&f);
        let named = rel.components().any(|c| {
            let n = c.as_os_str().to_string_lossy();
            MARKS.is_match(n.as_bytes())
        });
        let read = f.extension().is_some_and(|e| {
            let e = e.to_string_lossy().to_lowercase();
            READ.contains(&e.as_str())
        }) && f.metadata().is_ok_and(|m| m.len() <= LARGEST);
        if named || (read && file_has(&f, &MARKS)) {
            tracing::info!("{}: {SOFTDENCHI}'s", rel.display());
            return Some(SOFTDENCHI);
        }
    }
    None
}

/// Whether a path (in a game's folder) is in a crack's folder, or is one.
fn crack_path(rel: &Path) -> bool {
    rel.components()
        .any(|c| crack_folder(&c.as_os_str().to_string_lossy()))
}

/// Whether a file's bytes have a match of `marks` (read a piece at a time,
/// the pieces overlapping by more than a match's length).
fn file_has(path: &Path, marks: &regex::bytes::Regex) -> bool {
    const PIECE: usize = 8 << 20;
    const OVERLAP: usize = 64;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut buf = vec![0u8; PIECE + OVERLAP];
    let mut kept = 0;
    loop {
        let n = match f.read(&mut buf[kept..]) {
            Ok(0) | Err(_) => return false,
            Ok(n) => n,
        };
        let end = kept + n;
        if marks.is_match(&buf[..end]) {
            return true;
        }
        let from = end.saturating_sub(OVERLAP);
        buf.copy_within(from..end, 0);
        kept = end - from;
    }
}

/// A name's letters and digits only, lowercased ("Lamp Street!" →
/// "lampstreet").
fn squeeze(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Where a Wine prefix's drive C: is (Proton's in its pfx), if it's made.
pub fn drive_c_of(prefix: &Path) -> Option<PathBuf> {
    [prefix.join("pfx/drive_c"), prefix.join("drive_c")]
        .into_iter()
        .find(|d| d.is_dir())
}

/// Folders an installer may have put a game in, on a drive C:
/// (`drive_c`): its Program Files folders, and its top.
fn install_roots(drive_c: &Path) -> Vec<PathBuf> {
    vec![
        drive_c.join("Program Files (x86)"),
        drive_c.join("Program Files"),
        drive_c.to_owned(),
    ]
}

/// Folders that are Windows' own (or Wine's, or Ichioshi's), on a drive C:
/// and in its Program Files: never a game's an installer made.
const WINDOWS_OWN: &[&str] = &[
    "windows",
    "users",
    "programdata",
    "program files",
    "program files (x86)",
    "common files",
    "internet explorer",
    "windows media player",
    "windows nt",
    "windows mail",
    "windows photo viewer",
    "windows defender",
    "windowsapps",
    "microsoft",
    "microsoft.net",
    "ichioshi",
    "steam",
    INSTALLED,
];

/// Where an installer run since `since` put a game: a folder in one of
/// `roots` made (or changed) since, not one of Windows' own, with a
/// program in it to start the game (see guess_exe); of those, the one
/// whose program or name is the game's (`title`), else the biggest. The
/// folder, and its program (relative to it).
fn installed_since(
    roots: &[PathBuf],
    since: SystemTime,
    title: &str,
) -> Option<(PathBuf, PathBuf)> {
    let wanted = squeeze(title);
    let mut best: Option<((bool, u64), PathBuf, PathBuf)> = None;
    for root in roots {
        for e in std::fs::read_dir(root).into_iter().flatten().flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_lowercase();
            if !p.is_dir()
                || name.starts_with('.')
                || WINDOWS_OWN.iter().any(|w| w.eq_ignore_ascii_case(&name))
            {
                continue;
            }
            let made = (e.metadata().and_then(|m| m.modified())).is_ok_and(|t| t >= since);
            if !made {
                continue;
            }
            let Some(program) = guess_exe(&p, title) else {
                continue;
            };
            let program_stem = program.file_stem().unwrap_or_default().to_string_lossy();
            let named = !wanted.is_empty()
                && [squeeze(&name), squeeze(&program_stem)]
                    .iter()
                    .any(|s| !s.is_empty() && (s.contains(&wanted) || wanted.contains(s.as_str())));
            let size: u64 = (files_in(&p).iter())
                .filter_map(|f| f.metadata().ok())
                .map(|m| m.len())
                .sum();
            if best.as_ref().is_none_or(|(k, _, _)| (named, size) > *k) {
                best = Some(((named, size), p, program));
            }
        }
    }
    best.map(|(_, p, program)| (p, program))
}

/// A release's game, its installer run (since `since`), found where the
/// installer put it: in the game's folder (`game`), as it was told
/// (INSTALLED) or in a folder of its own; or on its Windows' drive C:
/// (`drive_c`, its Wine prefix's; on Windows, this computer's Program
/// Files). One on a prefix's drive C: is moved into the game's folder
/// (INSTALLED), as the rest of the game is, and a link to it left where it
/// was (where the installer wrote down it is). The game's folder, and its
/// program (relative to it).
pub fn take_installed(
    game: &Path,
    drive_c: Option<&Path>,
    since: SystemTime,
    title: &str,
) -> Result<(PathBuf, PathBuf)> {
    let into = game.join(INSTALLED);
    if let Some(p) = guess_exe(&into, title) {
        return Ok((game.to_owned(), Path::new(INSTALLED).join(p)));
    }
    let mut roots = vec![game.to_owned()];
    if let Some(c) = drive_c {
        roots.extend(install_roots(c));
    }
    if cfg!(windows) {
        for v in ["ProgramFiles(x86)", "ProgramFiles"] {
            roots.extend(std::env::var_os(v).map(PathBuf::from));
        }
    }
    let (found, program) = installed_since(&roots, since, title).context(
        "the installer closed, but no program to start the game was found (Ichioshi checks the \
         game's folder, drive D: on the phone, and Program Files)",
    )?;
    tracing::info!("its installer put the game in {}", found.display());
    if let Ok(rel) = found.strip_prefix(game) {
        return Ok((game.to_owned(), rel.join(program)));
    }
    // (On Windows, where it was installed: Windows knows it there.)
    if cfg!(windows) {
        return Ok((found, program));
    }
    move_over(&found, &into)
        .with_context(|| format!("couldn't move it from {} into its folder", found.display()))?;
    std::fs::remove_dir_all(&found)
        .with_context(|| format!("couldn't clear {} after moving it", found.display()))?;
    #[cfg(unix)]
    if let Err(e) = std::os::unix::fs::symlink(&into, &found) {
        tracing::warn!("couldn't link {} to its new place: {e}", found.display());
    }
    Ok((game.to_owned(), Path::new(INSTALLED).join(program)))
}

/// As take_installed; its installer having installed nothing to be found,
/// the release's own program (see guess_exe), if it has one: what was
/// taken for its installer wasn't the game's (a tool's: "Install
/// Fonts.exe").
pub fn take_installed_or_own(
    game: &Path,
    drive_c: Option<&Path>,
    since: SystemTime,
    title: &str,
) -> Result<(PathBuf, PathBuf)> {
    take_installed(game, drive_c, since, title).or_else(|e| match guess_exe(game, title) {
        Some(own) => {
            tracing::info!("{e:#}: its own program taken, {}", own.display());
            Ok((game.to_owned(), own))
        }
        None => Err(e),
    })
}

/// Where a game's patches wait, in its folder, for its installer to have
/// been run (on the phone, run when it's first played).
pub const PATCHES_KEPT: &str = ".patches";

/// A game's patches (`files`: each one's first file, its parts beside
/// it), kept in its folder (PATCHES_KEPT) to be put in once its installer
/// has run. The first of each, as kept, in turn.
pub fn keep_patches(files: &[PathBuf], game: &Path) -> Result<Vec<PathBuf>> {
    let kept = game.join(PATCHES_KEPT);
    std::fs::create_dir_all(&kept)?;
    let mut firsts = Vec::new();
    for (i, f) in files.iter().enumerate() {
        // (Each in a folder of its own: its parts together, apart from others'.)
        let to = kept.join(format!("{i:02}"));
        std::fs::create_dir_all(&to)?;
        let (set, _) = crate::vn::free_sites::part_of(f);
        let parts: Vec<PathBuf> = (f.parent().map(files_in).unwrap_or_default().into_iter())
            .filter(|p| p.parent() == f.parent())
            .filter(|p| p == f || crate::vn::free_sites::part_of(p).0 == set)
            .collect();
        for p in parts {
            let Some(name) = p.file_name() else { continue };
            if std::fs::rename(&p, to.join(name)).is_err() {
                std::fs::copy(&p, to.join(name))
                    .with_context(|| format!("couldn't keep {}", p.display()))?;
            }
        }
        if let Some(name) = f.file_name() {
            firsts.push(to.join(name));
        }
    }
    Ok(firsts)
}

/// The patches kept in a game's folder (see keep_patches), in turn: each
/// one's first file.
pub fn kept_patches(game: &Path) -> Vec<PathBuf> {
    let mut sets: Vec<PathBuf> = (std::fs::read_dir(game.join(PATCHES_KEPT))
        .into_iter()
        .flatten()
        .flatten())
    .map(|e| e.path())
    .filter(|p| p.is_dir())
    .collect();
    sets.sort();
    sets.iter()
        .filter_map(|set| {
            let files = files_in(set);
            (files.iter())
                .find(|f| crate::vn::free_sites::part_of(f).1 == 1)
                .or(files.first())
                .cloned()
        })
        .collect()
}

/// The program that starts a game installed in `dir` (relative to it): a
/// Ren'Py game's launcher (see renpy_launcher), else its Windows programs
/// that aren't an uninstaller, a setup or a helper (see passed_over), the
/// one nearest the top, then named like the game (`title`), then the
/// biggest.
pub fn guess_exe(dir: &Path, title: &str) -> Option<PathBuf> {
    if let Some(p) = renpy_launcher(dir) {
        return Some(p);
    }
    if let Some(l) = release_launcher(dir) {
        return Some(l.program);
    }
    let wanted = squeeze(title);
    let mut best: Option<(usize, bool, u64, PathBuf)> = None;
    for f in files_in(dir) {
        if !f.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
            continue;
        }
        let Ok(rel) = f.strip_prefix(dir) else {
            continue;
        };
        if passed_over(rel).is_some() {
            continue;
        }
        let stem = f
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let depth = rel.components().count();
        let named = !wanted.is_empty() && {
            let s = squeeze(&stem);
            !s.is_empty() && (wanted.contains(&s) || s.contains(&wanted))
        };
        let size = f.metadata().map(|m| m.len()).unwrap_or(0);
        let better = match &best {
            None => true,
            Some((d, n, sz, _)) => {
                (depth, !named, std::cmp::Reverse(size)) < (*d, !*n, std::cmp::Reverse(*sz))
            }
        };
        if better {
            best = Some((depth, named, size, rel.to_owned()));
        }
    }
    best.map(|(_, _, _, p)| p)
}

/// A game's folder with no program in it, but the game packed again in
/// it (an archive in the download's archive, or a disc image, two folders
/// down at most): each opened where it is, into a folder of its name, as
/// a download is (its installer run, if that's all it holds; with one of
/// `passwords`), then taken out (a RAR's other parts too). How many.
pub fn open_packed(dir: &Path, starts: &Starts, passwords: &[String]) -> Result<usize> {
    let packed: Vec<PathBuf> = (files_in(dir).into_iter())
        .filter(|f| {
            f.strip_prefix(dir)
                .is_ok_and(|r| r.components().count() <= 3)
        })
        .filter(|f| {
            let ext = f
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            ["zip", "7z", "rar", "iso"].contains(&ext.as_str())
                && crate::vn::free_sites::part_of(f).1 == 1
        })
        .filter(|f| {
            form_of(f).is_ok_and(|k| matches!(k, Form::Zip | Form::SevenZ | Form::Rar | Form::Disc))
        })
        .collect();
    for f in &packed {
        let (set, _) = crate::vn::free_sites::part_of(f);
        let into = f.with_file_name(
            f.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .map(|s| match s.to_ascii_lowercase().rfind(".part") {
                    Some(at) => s[..at].to_owned(),
                    None => s,
                })
                .unwrap_or_else(|| "game".into()),
        );
        tracing::info!("{}: the game packed again in it: opened", f.display());
        set_up(f, &into, starts, passwords)
            .with_context(|| format!("{} in it couldn't be opened", file_name(f)))?;
        // (It, and its other parts: what it held is beside them now.)
        let parts: Vec<PathBuf> = (f.parent().map(files_in).unwrap_or_default().into_iter())
            .filter(|p| p.parent() == f.parent())
            .filter(|p| {
                let rar = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("rar"));
                p == f || (rar && crate::vn::free_sites::part_of(p).0 == set)
            })
            .collect();
        for p in parts {
            let _ = std::fs::remove_file(p);
        }
    }
    Ok(packed.len())
}

/// A file's name, as said.
fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// What's in a game's folder, said when its program can't be found: what
/// its top holds (folders with a "/"), and the Windows programs in it, each
/// with why it isn't taken for the game's.
pub fn what_is_in(dir: &Path) -> String {
    const SHOWN: usize = 8;
    let list = |items: Vec<String>| -> String {
        let more = items.len().saturating_sub(SHOWN);
        let mut said = items.into_iter().take(SHOWN).collect::<Vec<_>>().join(", ");
        if more > 0 {
            said.push_str(&format!(" and {more} more"));
        }
        said
    };
    let mut top: Vec<String> = (std::fs::read_dir(dir).into_iter().flatten().flatten())
        .map(|e| {
            let mut n = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir() {
                n.push('/');
            }
            n
        })
        .collect();
    top.sort();
    if top.is_empty() {
        return "the folder is empty".into();
    }
    let programs: Vec<String> = (files_in(dir).iter())
        .filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
        .filter_map(|f| f.strip_prefix(dir).ok())
        .map(|rel| match passed_over(rel) {
            Some(why) => format!("{} ({why})", rel.display()),
            None => rel.display().to_string(),
        })
        .collect();
    let mut said = format!("the folder has {}", list(top));
    if programs.is_empty() {
        said.push_str("; no Windows program in it");
    } else {
        said.push_str(&format!("; its programs: {}", list(programs)));
    }
    said
}

/// A Ren'Py game's launcher (relative to `dir`): the program beside the
/// script of its name ("Lamp.exe" by "Lamp.py") and Ren'Py's own folders
/// (renpy, lib), the one nearest the top. Not the copies of it in
/// lib/windows-i686 and the like: started by themselves they look for the
/// script a folder short, and the game doesn't start.
pub fn renpy_launcher(dir: &Path) -> Option<PathBuf> {
    let mut best: Option<(usize, PathBuf)> = None;
    for f in files_in(dir) {
        if !f.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
            continue;
        }
        let (Some(folder), Some(stem)) = (f.parent(), f.file_stem()) else {
            continue;
        };
        let script = folder.join(format!("{}.py", stem.to_string_lossy()));
        let renpy = folder.join("renpy").is_dir() || folder.join("lib").is_dir();
        if !script.is_file() || !renpy {
            continue;
        }
        let Ok(rel) = f.strip_prefix(dir) else {
            continue;
        };
        let depth = rel.components().count();
        if best.as_ref().is_none_or(|(d, _)| depth < *d) {
            best = Some((depth, rel.to_owned()));
        }
    }
    best.map(|(_, p)| p)
}

/// A program a game's release starts it through, and the game's program it
/// starts (both relative to the game's folder).
#[derive(Debug, PartialEq, Eq)]
pub struct ReleaseLauncher {
    pub program: PathBuf,
    pub starts: PathBuf,
}

/// The launcher a game's release starts it through, when it ships one: a
/// loader that starts the game's program with a library of its own put in,
/// set up by SmartSteamEmu.ini beside it, which names the game's program
/// ("[Launcher]", "Target = Lamp.exe"). Started by itself, without the
/// loader, the game's program finds no Steam and closes. The loader is the
/// program beside the ini built for the same Windows as the game's (32- or
/// 64-bit: "LAUNCHER.exe" or "LAUNCHER_x64.exe"), named a launcher or
/// loader, or one that names the ini inside. The one nearest the top.
pub fn release_launcher(dir: &Path) -> Option<ReleaseLauncher> {
    let mut best: Option<(usize, ReleaseLauncher)> = None;
    for ini in files_in(dir) {
        if !(ini.file_name()).is_some_and(|n| n.eq_ignore_ascii_case("SmartSteamEmu.ini")) {
            continue;
        }
        let (Some(folder), Ok(rel)) = (ini.parent(), ini.strip_prefix(dir)) else {
            continue;
        };
        let depth = rel.components().count();
        if depth > 4 || best.as_ref().is_some_and(|(d, _)| *d <= depth) {
            continue;
        }
        let Some(target) = std::fs::read(&ini)
            .ok()
            .and_then(|b| ini_value(&b, "Launcher", "Target"))
            .and_then(|t| inside(t.trim_matches('"')))
            .map(|t| folder.join(t))
            .filter(|t| t.is_file())
        else {
            continue;
        };
        let Some(machine) = pe_machine(&target) else {
            continue;
        };
        // (Named so, else naming the ini inside; for the game's Windows.)
        let mut found: Option<(bool, PathBuf)> = None;
        for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let f = e.path();
            if f == target
                || !f.is_file()
                || !f.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe"))
                || pe_machine(&f) != Some(machine)
            {
                continue;
            }
            let stem = (f.file_stem())
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let named = stem.contains("launch") || stem.contains("loader");
            if !named && !names_the_ini(&f) {
                continue;
            }
            let better = match &found {
                None => true,
                Some((n, p)) => (!named, &f) < (!*n, p),
            };
            if better {
                found = Some((named, f));
            }
        }
        let (Some((_, program)), Ok(starts)) = (found, target.strip_prefix(dir)) else {
            continue;
        };
        let Ok(program) = program.strip_prefix(dir) else {
            continue;
        };
        best = Some((
            depth,
            ReleaseLauncher {
                program: program.to_owned(),
                starts: starts.to_owned(),
            },
        ));
    }
    best.map(|(_, l)| l)
}

/// Whether a program names SmartSteamEmu's ini (or itself) inside, as its
/// loader does (as text or as Windows' UTF-16).
fn names_the_ini(program: &Path) -> bool {
    // (A loader is small: a big program isn't one, and isn't read.)
    if program.metadata().map_or(true, |m| m.len() > 8 << 20) {
        return false;
    }
    let Ok(bytes) = std::fs::read(program) else {
        return false;
    };
    let wide: Vec<u8> = (b"SmartSteamEmu".iter()).flat_map(|&c| [c, 0]).collect();
    (bytes.windows(13)).any(|w| w.eq_ignore_ascii_case(b"SmartSteamEmu"))
        || (bytes.windows(wide.len())).any(|w| w.eq_ignore_ascii_case(&wide))
}

/// A Windows program's machine (0x14c: 32-bit x86, 0x8664: 64-bit), from
/// its PE header.
fn pe_machine(program: &Path) -> Option<u16> {
    let mut head = vec![0u8; 4096];
    let n = std::fs::File::open(program).ok()?.read(&mut head).ok()?;
    head.truncate(n);
    if !head.starts_with(b"MZ") {
        return None;
    }
    let at = u32::from_le_bytes(head.get(0x3c..0x40)?.try_into().ok()?) as usize;
    if head.get(at..at + 4)? != b"PE\0\0" {
        return None;
    }
    Some(u16::from_le_bytes(
        head.get(at + 4..at + 6)?.try_into().ok()?,
    ))
}

/// A value in an ini file (UTF-8, Windows' ANSI or UTF-16 with its mark):
/// `key`'s in `[section]`, names matched whatever their case.
fn ini_value(bytes: &[u8], section: &str, key: &str) -> Option<String> {
    let text = match bytes {
        [0xff, 0xfe, rest @ ..] => String::from_utf16_lossy(
            &(rest.as_chunks::<2>().0.iter())
                .map(|c| u16::from_le_bytes(*c))
                .collect::<Vec<_>>(),
        ),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    };
    let mut here = false;
    for line in text.lines() {
        let line = line.trim().trim_start_matches('\u{feff}');
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            here = name.trim().eq_ignore_ascii_case(section);
        } else if here
            && let Some((k, v)) = line.split_once('=')
            && k.trim().eq_ignore_ascii_case(key)
        {
            let v = v.trim();
            return (!v.is_empty()).then(|| v.to_owned());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_of(path: &Path, files: &[(&str, &[u8])]) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, body) in files {
            z.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(body).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn what_a_file_is() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str, body: &[u8]| {
            let p = dir.path().join(name);
            std::fs::write(&p, body).unwrap();
            form_of(&p).unwrap()
        };
        assert_eq!(at("a.7z", b"7z\xBC\xAF\x27\x1C\x00\x04"), Form::SevenZ);
        assert_eq!(at("a.rar", b"Rar!\x1A\x07\x01\x00"), Form::Rar);
        assert_eq!(
            at("a.exe", b"MZ....Inno Setup Setup Data (6.2.0)"),
            Form::Inno
        );
        assert_eq!(at("b.exe", b"MZ....NullsoftInst...."), Form::Nsis);
        assert_eq!(at("c.exe", b"MZ just a program"), Form::Exe);
        assert_eq!(at("readme.txt", b"hello"), Form::Other);
        // (A disc image: ISO 9660's mark 32 KB in; UDF's.)
        let mut iso = vec![0u8; 0x8001];
        iso.extend_from_slice(b"CD001\x01");
        assert_eq!(at("lamp.iso", &iso), Form::Disc);
        let mut udf = vec![0u8; 0x8001];
        udf.extend_from_slice(b"BEA01\x01");
        assert_eq!(at("lamp.img", &udf), Form::Disc);
        assert!(!Form::Disc.installer());
        assert!(Form::Inno.installer() && !Form::Zip.installer());
        assert_eq!(
            silent_args(Form::Nsis, r"Z:\games\Lamp"),
            ["/S", r"/D=Z:\games\Lamp"]
        );
        assert_eq!(
            windows_path(
                Path::new("/games/Lamp Street"),
                &Starts::Under(&|_| bail!("unused"))
            ),
            r"Z:\games\Lamp Street"
        );
    }

    /// A game's archive (wrapped in a folder) set up; its program found,
    /// past its uninstaller and its setup.
    #[test]
    fn a_games_archive_set_up() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("lamp.zip");
        zip_of(
            &file,
            &[
                ("Lamp Street/LampStreet.exe", b"MZ game".as_slice()),
                ("Lamp Street/unins000.exe", b"MZ uninstaller"),
                ("Lamp Street/redist/setup.exe", b"MZ setup"),
                ("Lamp Street/data.xp3", b"data"),
                ("../escape.txt", b"no"),
            ],
        );
        let game = dir.path().join("Game");
        set_up(&file, &game, &Starts::Itself, &[]).unwrap();
        assert!(
            game.join("data.xp3").is_file(),
            "the wrapping folder left out"
        );
        assert!(!dir.path().join("escape.txt").exists());
        assert!(!game.with_extension("unpacking").exists());
        assert_eq!(
            guess_exe(&game, "Lamp Street"),
            Some(PathBuf::from("LampStreet.exe"))
        );
    }

    /// A game's archive holding the game packed again (its own archive,
    /// beside a download site's link): no program at first; the inner
    /// archive opened where it is, then taken out, and its program found.
    #[test]
    fn a_game_packed_twice() {
        let dir = tempfile::tempdir().unwrap();
        let inner = dir.path().join("inner.zip");
        zip_of(
            &inner,
            &[
                ("Lamp Street/LampStreet.exe", b"MZ game".as_slice()),
                ("Lamp Street/data.xp3", b"data"),
            ],
        );
        let file = dir.path().join("lamp.zip");
        zip_of(
            &file,
            &[
                ("Lamp Street.zip", std::fs::read(&inner).unwrap().as_slice()),
                ("Visit the site.url", b"[InternetShortcut]"),
            ],
        );
        let game = dir.path().join("Game");
        set_up(&file, &game, &Starts::Itself, &[]).unwrap();
        assert_eq!(guess_exe(&game, "Lamp Street"), None);
        assert_eq!(open_packed(&game, &Starts::Itself, &[]).unwrap(), 1);
        assert_eq!(
            guess_exe(&game, "Lamp Street"),
            Some(PathBuf::from("Lamp Street/LampStreet.exe"))
        );
        assert!(game.join("Lamp Street/data.xp3").is_file());
        assert!(!game.join("Lamp Street.zip").exists(), "taken out");
        assert!(!game.join("Lamp Street.unpacking").exists());
        // (Nothing packed left: nothing opened.)
        assert_eq!(open_packed(&game, &Starts::Itself, &[]).unwrap(), 0);
    }

    /// A game on a disc image (in its download's archive): opened with
    /// this computer's bsdtar, and its program found. (bsdtar makes the
    /// image too: without it, nothing to try.)
    #[test]
    fn a_game_on_a_disc_image() {
        let dir = tempfile::tempdir().unwrap();
        let disc = dir.path().join("disc");
        std::fs::create_dir_all(disc.join("NIGHT")).unwrap();
        std::fs::write(disc.join("NIGHT/NIGHT.EXE"), b"MZ game").unwrap();
        std::fs::write(disc.join("AUTORUN.INF"), b"[autorun]").unwrap();
        let iso = dir.path().join("Night Tide.iso");
        let made = Command::new("bsdtar")
            .args(["--format", "iso9660", "-cf"])
            .arg(&iso)
            .arg("-C")
            .arg(&disc)
            .arg(".")
            .status();
        if !made.is_ok_and(|s| s.success()) {
            eprintln!("no bsdtar here: not tried");
            return;
        }
        assert_eq!(form_of(&iso).unwrap(), Form::Disc);
        let file = dir.path().join("night.zip");
        zip_of(
            &file,
            &[(
                "Night Tide/Night Tide.iso",
                std::fs::read(&iso).unwrap().as_slice(),
            )],
        );
        let game = dir.path().join("Game");
        set_up(&file, &game, &Starts::Itself, &[]).unwrap();
        assert_eq!(guess_exe(&game, "Night Tide"), None);
        assert_eq!(open_packed(&game, &Starts::Itself, &[]).unwrap(), 1);
        let exe = guess_exe(&game, "Night Tide").unwrap();
        assert_eq!(
            exe.to_string_lossy().to_lowercase(),
            "night tide/night/night.exe"
        );
        assert!(!game.join("Night Tide.iso").exists());
    }

    /// A game's program found six folders down (a download site's folder,
    /// then a release's own), not further; what's in a folder with none,
    /// said: its top, and its programs with why each was passed over.
    #[test]
    fn a_folder_with_no_program_said() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Game");
        let put = |rel: &str| {
            let p = game.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"MZ").unwrap();
        };
        put("Site/Lamp Street/a/b/c/Lamp.exe");
        assert_eq!(
            guess_exe(&game, "Lamp"),
            Some(PathBuf::from("Site/Lamp Street/a/b/c/Lamp.exe"))
        );
        std::fs::remove_dir_all(&game).unwrap();
        put("Site/Lamp Street/a/b/c/d/Lamp.exe");
        put("Site/setup.exe");
        put("Visit the site.url");
        assert_eq!(guess_exe(&game, "Lamp"), None);
        assert_eq!(
            what_is_in(&game),
            "the folder has Site/, Visit the site.url; its programs: \
             Site/Lamp Street/a/b/c/d/Lamp.exe (too far down), \
             Site/setup.exe (a setup's or a helper's name)"
        );
        std::fs::remove_dir_all(&game).unwrap();
        put("readme.txt");
        assert_eq!(
            what_is_in(&game),
            "the folder has readme.txt; no Windows program in it"
        );
        std::fs::remove_dir_all(&game).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        assert_eq!(what_is_in(&game), "the folder is empty");
    }

    /// A release of a game's installer (its setup at the top, its data
    /// beside it, a crack's folder): its crack's program isn't taken for
    /// the game's, and its installer is found. A release of the game
    /// installed, with a crack's folder or a settings program named
    /// "setup" beside it: its own program, no installer.
    #[test]
    fn a_release_of_its_installer() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Game");
        let put = |rel: &str, bytes: &[u8]| {
            let p = game.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        };
        put("LAMPsetup.exe", b"MZ an installer of its own kind");
        put("data.pak", b"its installer's pictures");
        put("product/lamp.pak", b"the game's data");
        put(
            "Crack/lamp.exe",
            b"MZ the game's program, cracked: a bigger one",
        );
        put("Site.url", b"[InternetShortcut]");
        assert_eq!(guess_exe(&game, "Lamp Street"), None);
        assert!(
            what_is_in(&game).contains("Crack/lamp.exe (in a crack's folder)"),
            "{}",
            what_is_in(&game)
        );
        assert_eq!(
            release_installer(&game, "Lamp Street"),
            Some(PathBuf::from("LAMPsetup.exe"))
        );
        // (One made by Inno Setup, named as the game: its installer too.)
        std::fs::remove_file(game.join("LAMPsetup.exe")).unwrap();
        put("Lamp Street.exe", b"MZ Inno Setup Setup Data (6.2.0)");
        assert_eq!(
            release_installer(&game, "Lamp Street"),
            Some(PathBuf::from("Lamp Street.exe"))
        );

        // The game installed, its crack beside it: its own program.
        std::fs::remove_dir_all(&game).unwrap();
        put("Lamp.exe", b"MZ the game");
        put("Crack/Lamp.exe", b"MZ the game, cracked, a bigger one");
        put("Setup.exe", b"MZ its settings");
        assert_eq!(guess_exe(&game, "Lamp"), Some(PathBuf::from("Lamp.exe")));
        assert_eq!(release_installer(&game, "Lamp"), None);
        // (A crack's folder by its other names.)
        for name in ["Crack", "crack fix", "NoDVD", "Lamp [Cracked]"] {
            assert!(crack_folder(name), "{name}");
        }
        for name in ["Crackle Street", "Lamp", "data"] {
            assert!(!crack_folder(name), "{name}");
        }
    }

    /// A release whose game is protected by SoftDenchi (its installer
    /// installs SoftDenchi's runtime with it): seen by its runtime's files'
    /// names, or by its name in its programs (as programs keep it: UTF-16,
    /// Shift-JIS; a self-extracting archive's files' names; a match across
    /// two of the pieces a program's read in), never by a crack's, nor by
    /// data that isn't read; and SoftDenchi's runtime's programs never
    /// taken for the game.
    #[test]
    fn a_release_protected_by_softdenchi() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Game");
        let put = |rel: &str, bytes: &[u8]| {
            let p = game.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        };
        put("LAMPsetup.exe", b"MZ an installer of its own kind");
        put("product/lamp.pak", b"the game's data, SoftDenchi in it");
        put("Crack/lamp.exe", b"MZ the game, cracked, past SoftDenchi");
        assert_eq!(protection_in(&game), None);
        // Its runtime's files, by name.
        put("product/sdrt5030/instd_sdrt5030.bat", b"@echo off");
        assert_eq!(protection_in(&game), Some("SoftDenchi"));
        std::fs::remove_dir_all(game.join("product/sdrt5030")).unwrap();
        // Named in a program.
        let utf16: Vec<u8> = ("SoftDenchi Runtime Program".encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect();
        let sjis = b"\x83\x5c\x83\x74\x83\x67\x93\x64\x92\x72 runtime";
        let sfx = b"Rar!\x1a\x07\x01\x00 sdrt5030_x64.exe";
        for (i, bytes) in [utf16.as_slice(), sjis, sfx].into_iter().enumerate() {
            put("product/runtime.exe", &[b"MZ ".as_slice(), bytes].concat());
            assert_eq!(protection_in(&game), Some("SoftDenchi"), "{i}");
        }
        put("product/runtime.exe", b"MZ another runtime");
        assert_eq!(protection_in(&game), None);
        // (Across two pieces: "Soft" the first's end, "Denchi" the next's.)
        let mut big = vec![b'x'; (8 << 20) + 64 - 4];
        big.extend(b"SoftDenchi Runtime");
        put("product/runtime.exe", &big);
        assert_eq!(protection_in(&game), Some("SoftDenchi"));
        // Its runtime's programs: never the game's.
        for name in ["sdrt5030_win32.exe", "SoftDenchiRuntime.exe"] {
            assert!(passed_over(Path::new(name)).is_some(), "{name}");
        }
        assert_eq!(passed_over(Path::new("lamp.exe")), None);
    }

    /// A release's installer run (one of its own kind, its windows shown:
    /// it installs where it likes, on its prefix's drive C:), and the game
    /// found where it put it: moved into the game's folder, a link to it
    /// left where it was (where the installer wrote down it is). Folders
    /// it didn't make, or Windows' own it changed, aren't it; nor is the
    /// release's own data.
    #[cfg(unix)]
    #[test]
    fn an_installers_game_found_where_it_put_it() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Game");
        let drive_c = dir.path().join("prefix/pfx/drive_c");
        let put = |p: &Path, bytes: &[u8]| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        };
        put(&game.join("LAMPsetup.exe"), b"MZ an installer");
        put(
            &game.join("product/lamp.exe"),
            b"MZ the game, to be installed",
        );
        put(&game.join("Crack/lamp.exe"), b"MZ the game, cracked");
        // (Another game's, from before: not it.)
        put(
            &drive_c.join("Program Files (x86)/Old Soft/Old.exe"),
            b"MZ another game",
        );
        put(&drive_c.join("windows/system32/notepad.exe"), b"MZ");
        assert_eq!(
            drive_c_of(&dir.path().join("prefix")),
            Some(drive_c.clone())
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
        let since = SystemTime::now();
        std::thread::sleep(std::time::Duration::from_millis(50));
        // (What it installs: the game in its maker's folder, a program in
        // Windows' own Common Files.)
        let installs = format!(
            "mkdir -p '{c}/Program Files (x86)/Lamp Soft/Lamp Street' '{c}/Program Files (x86)/Common Files/Lamp' \
             && printf 'MZ the game' > '{c}/Program Files (x86)/Lamp Soft/Lamp Street/lamp.exe' \
             && printf 'data' > '{c}/Program Files (x86)/Lamp Soft/Lamp Street/lamp.pak' \
             && printf 'MZ' > '{c}/Program Files (x86)/Common Files/Lamp/helper.exe'",
            c = drive_c.display()
        );
        let make = |_: &Path| -> Result<Command> {
            let mut c = Command::new("sh");
            c.arg("-c").arg(&installs);
            Ok(c)
        };
        let installer = release_installer(&game, "Lamp Street").unwrap();
        run_installer(
            &game.join(installer),
            &game.join(INSTALLED),
            &Starts::Under(&make),
        )
        .unwrap();
        let (at, exe) = take_installed(&game, Some(&drive_c), since, "Lamp Street").unwrap();
        assert_eq!(
            (at.as_path(), exe.as_path()),
            (game.as_path(), Path::new("Installed/Lamp Street/lamp.exe"))
        );
        assert_eq!(std::fs::read(game.join(&exe)).unwrap(), b"MZ the game");
        assert!(game.join("Installed/Lamp Street/lamp.pak").is_file());
        // (Where the installer put it: a link to it now.)
        let was = drive_c.join("Program Files (x86)/Lamp Soft");
        assert!(was.symlink_metadata().unwrap().file_type().is_symlink());
        assert_eq!(
            std::fs::read(was.join("Lamp Street/lamp.exe")).unwrap(),
            b"MZ the game"
        );
        assert!(
            drive_c
                .join("Program Files (x86)/Old Soft/Old.exe")
                .is_file()
        );
        // (Found again, as it is now: where it was told.)
        let again = take_installed(&game, Some(&drive_c), since, "Lamp Street").unwrap();
        assert_eq!(again, (game.clone(), exe));

        // An installer that put nothing anywhere: said; unless the release
        // has a program of its own (what was taken for its installer being
        // a tool's): that one.
        let empty = dir.path().join("Empty");
        put(&empty.join("setup.exe"), b"MZ");
        let e = take_installed_or_own(&empty, Some(&drive_c), SystemTime::now(), "Lamp Street")
            .unwrap_err();
        assert!(format!("{e:#}").contains("the installer closed"), "{e:#}");
        let tool = dir.path().join("Tool");
        put(&tool.join("Install Fonts.exe"), b"MZ fonts");
        put(&tool.join("Lamp Street/lamp.exe"), b"MZ the game");
        assert_eq!(
            release_installer(&tool, "Lamp Street"),
            Some(PathBuf::from("Install Fonts.exe"))
        );
        assert_eq!(
            take_installed_or_own(&tool, Some(&drive_c), SystemTime::now(), "Lamp Street").unwrap(),
            (tool.clone(), PathBuf::from("Lamp Street/lamp.exe"))
        );

        // One told where (Inno Setup's, NSIS's): found there.
        let told = dir.path().join("Told");
        put(&told.join("Installed/Lamp.exe"), b"MZ");
        assert_eq!(
            take_installed(&told, None, SystemTime::now(), "Lamp").unwrap(),
            (told.clone(), PathBuf::from("Installed/Lamp.exe"))
        );
    }

    /// A game's patches kept till its installer has run (on the phone):
    /// each in turn, a RAR's parts together; put in after.
    #[test]
    fn patches_kept_for_after_its_installer() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join(".downloads");
        let game = dir.path().join("Game");
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        for name in [
            "Lamp Patch.part1.rar",
            "Lamp Patch.part2.rar",
            "Lamp Street.part1.rar",
        ] {
            std::fs::write(downloads.join(name), name).unwrap();
        }
        zip_of(&downloads.join("Voices.zip"), &[("voice.pak", b"voices")]);
        let kept = keep_patches(
            &[
                downloads.join("Lamp Patch.part1.rar"),
                downloads.join("Voices.zip"),
            ],
            &game,
        )
        .unwrap();
        assert_eq!(kept, kept_patches(&game));
        let names: Vec<String> = kept.iter().map(|p| file_name(p)).collect();
        assert_eq!(names, ["Lamp Patch.part1.rar", "Voices.zip"]);
        assert!(kept[0].with_file_name("Lamp Patch.part2.rar").is_file());
        // (Another set's parts: left.)
        assert!(downloads.join("Lamp Street.part1.rar").is_file());
        let home = game.join("Installed");
        std::fs::create_dir_all(&home).unwrap();
        patch(&kept[1], &home, &Starts::Itself, &[]).unwrap();
        assert_eq!(std::fs::read(home.join("voice.pak")).unwrap(), b"voices");
    }

    /// A Windows program's bytes: its PE header (for this machine), then
    /// `body`, `size` bytes in all.
    fn pe(machine: u16, body: &[u8], size: usize) -> Vec<u8> {
        let mut b = vec![0u8; 0x40];
        b[..2].copy_from_slice(b"MZ");
        b[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        b.extend_from_slice(b"PE\0\0");
        b.extend_from_slice(&machine.to_le_bytes());
        b.extend_from_slice(body);
        b.resize(size.max(b.len()), 0);
        b
    }

    /// A release that starts its game through a loader of its own (set up
    /// by SmartSteamEmu.ini, which names the game's program): the loader
    /// started, the one for the game's Windows (32- or 64-bit), named so
    /// or naming the ini inside; the ini in UTF-16 too. No ini, an ini
    /// naming no program there, or no loader for the game's Windows: the
    /// game's own program, as before.
    #[test]
    fn a_release_started_through_its_launcher() {
        const X86: u16 = 0x14c;
        const X64: u16 = 0x8664;
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Game");
        std::fs::create_dir_all(&game).unwrap();
        let put = |name: &str, bytes: &[u8]| std::fs::write(game.join(name), bytes).unwrap();
        put("Lamp.exe", &pe(X86, b"game", 200_000));
        put("LAUNCHER.exe", &pe(X86, b"loader", 20_000));
        put("LAUNCHER_x64.exe", &pe(X64, b"loader", 24_000));
        put("data.xp3", b"data");
        put("SmartSteamEmu.dll", &pe(X86, b"emu", 30_000));
        assert_eq!(guess_exe(&game, "Lamp"), Some(PathBuf::from("Lamp.exe")));
        assert_eq!(release_launcher(&game), None);

        put(
            "SmartSteamEmu.ini",
            b"[Launcher]\r\nTarget = Lamp.exe\r\nStartIn = \r\n\r\n[SmartSteamEmu]\r\nAppId = 1\r\n",
        );
        assert_eq!(
            release_launcher(&game),
            Some(ReleaseLauncher {
                program: "LAUNCHER.exe".into(),
                starts: "Lamp.exe".into()
            })
        );
        assert_eq!(
            guess_exe(&game, "Lamp"),
            Some(PathBuf::from("LAUNCHER.exe"))
        );
        // (A 64-bit game: the 64-bit loader.)
        put("Lamp.exe", &pe(X64, b"game", 200_000));
        assert_eq!(
            guess_exe(&game, "Lamp"),
            Some(PathBuf::from("LAUNCHER_x64.exe"))
        );
        // (No loader for its Windows: the game's own program.)
        std::fs::remove_file(game.join("LAUNCHER_x64.exe")).unwrap();
        assert_eq!(guess_exe(&game, "Lamp"), Some(PathBuf::from("Lamp.exe")));
        // (Naming a program that isn't there: the same.)
        put("SmartSteamEmu.ini", b"[Launcher]\r\nTarget = Gone.exe\r\n");
        put("Lamp.exe", &pe(X86, b"game", 200_000));
        assert_eq!(guess_exe(&game, "Lamp"), Some(PathBuf::from("Lamp.exe")));

        // (In a folder of its own; the ini in UTF-16, the program in
        // quotes; a loader known by naming the ini.)
        let nested = dir.path().join("Nested");
        let inner = nested.join("Night Tide");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join("NightTide.exe"), pe(X86, b"game", 200_000)).unwrap();
        let names: Vec<u8> = ("SmartSteamEmu.ini".encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect();
        std::fs::write(inner.join("Start.exe"), pe(X86, &names, 20_000)).unwrap();
        std::fs::write(inner.join("Tool.exe"), pe(X86, b"tool", 20_000)).unwrap();
        let ini: Vec<u8> = [0xff, 0xfe]
            .into_iter()
            .chain(
                ("[launcher]\r\ntarget=\"NightTide.exe\"\r\n".encode_utf16())
                    .flat_map(u16::to_le_bytes),
            )
            .collect();
        std::fs::write(inner.join("SmartSteamEmu.ini"), ini).unwrap();
        assert_eq!(
            release_launcher(&nested),
            Some(ReleaseLauncher {
                program: "Night Tide/Start.exe".into(),
                starts: "Night Tide/NightTide.exe".into()
            })
        );
    }

    /// A patch's archive over its game: wrapped in a folder of its own
    /// (left out), or in the game's own folders (kept).
    #[test]
    fn a_patch_over_its_game() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Game");
        std::fs::create_dir_all(game.join("data")).unwrap();
        std::fs::write(game.join("data/scene.xp3"), "all ages").unwrap();
        std::fs::write(game.join("Lamp.exe"), "MZ").unwrap();
        let wrapped = dir.path().join("patch.zip");
        zip_of(
            &wrapped,
            &[("Lamp Patch/patch.xp3", b"restored".as_slice())],
        );
        patch(&wrapped, &game, &Starts::Itself, &[]).unwrap();
        assert_eq!(
            std::fs::read_to_string(game.join("patch.xp3")).unwrap(),
            "restored"
        );
        // (A new folder of the game's: kept as it is.)
        let new_folder = dir.path().join("voices.zip");
        zip_of(&new_folder, &[("voices/extra.ogg", b"voice".as_slice())]);
        patch(&new_folder, &game, &Starts::Itself, &[]).unwrap();
        assert!(game.join("voices/extra.ogg").is_file());
        // (Wrapped, the game's files in it: left out.)
        let wrapped_files = dir.path().join("wrapped.zip");
        zip_of(
            &wrapped_files,
            &[("Release/Lamp.exe", b"MZ patched".as_slice())],
        );
        patch(&wrapped_files, &game, &Starts::Itself, &[]).unwrap();
        assert_eq!(std::fs::read(game.join("Lamp.exe")).unwrap(), b"MZ patched");
        let in_place = dir.path().join("patch2.zip");
        zip_of(&in_place, &[("data/scene.xp3", b"restored".as_slice())]);
        patch(&in_place, &game, &Starts::Itself, &[]).unwrap();
        assert_eq!(
            std::fs::read_to_string(game.join("data/scene.xp3")).unwrap(),
            "restored"
        );
        assert!(game.join("Lamp.exe").is_file());
        assert!(!game.with_extension("patching").exists());
    }

    /// A patch packaged with an installer of its own and readmes beside its
    /// files ("InstallData", laid out as the game is): those files put in,
    /// not the package; and what an earlier Ichioshi put in whole of it
    /// taken out again.
    #[test]
    fn a_patch_with_its_own_installer() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Steam");
        std::fs::create_dir_all(game.join("plugin")).unwrap();
        std::fs::write(game.join("plugin/base.dll"), "base").unwrap();
        std::fs::write(game.join("data.xp3"), "all ages").unwrap();
        std::fs::write(game.join("lamp.cf"), "config").unwrap();
        std::fs::write(game.join("Lamp.exe"), "MZ").unwrap();
        let package = dir.path().join("RJ01207.zip");
        let files: &[(&str, &[u8])] = &[
            ("lamp-dlc/InstallData/plugin/extra.dll", b"extra"),
            ("lamp-dlc/InstallData/adults.xp3", b"restored"),
            ("lamp-dlc/InstallData/lamp.cf", b"config, restored"),
            ("lamp-dlc/InstallData/patch.xp3", b"patch"),
            ("lamp-dlc/Lamp_R18Patch.exe", b"MZ its own installer"),
            (
                "lamp-dlc/readme_en.txt",
                b"put InstallData's files in the game's folder",
            ),
        ];
        zip_of(&package, files);
        // (As an earlier Ichioshi put it in: the package whole.)
        for (name, bytes) in files {
            let to = game.join(name.trim_start_matches("lamp-dlc/"));
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::write(to, bytes).unwrap();
        }
        patch(&package, &game, &Starts::Itself, &[]).unwrap();
        assert_eq!(std::fs::read(game.join("adults.xp3")).unwrap(), b"restored");
        assert_eq!(
            std::fs::read(game.join("lamp.cf")).unwrap(),
            b"config, restored"
        );
        assert!(game.join("patch.xp3").is_file());
        assert!(game.join("plugin/extra.dll").is_file() && game.join("plugin/base.dll").is_file());
        for gone in ["InstallData", "Lamp_R18Patch.exe", "readme_en.txt"] {
            assert!(!game.join(gone).exists(), "{gone}");
        }
        assert!(game.join("data.xp3").is_file() && game.join("Lamp.exe").is_file());
        // (Put in again: the same.)
        patch(&package, &game, &Starts::Itself, &[]).unwrap();
        assert!(!game.join("InstallData").exists() && game.join("adults.xp3").is_file());
    }

    #[test]
    fn a_7z_unpacked() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::write(src.join("sub/a.txt"), "seven").unwrap();
        let archive = dir.path().join("a.7z");
        sevenz_rust2::compress_to_path(&src, &archive).unwrap();
        let out = dir.path().join("out");
        unpack(&archive, &out, &[]).unwrap();
        assert_eq!(
            std::fs::read_to_string(out.join("sub/a.txt")).unwrap(),
            "seven"
        );
    }

    /// A Kirikiri patch (its folder with .xp3 files, a version.dll and a
    /// folder beside them, under a folder of its own and a readme): that
    /// folder's contents beside the game's own .xp3 files, where its
    /// program is (inside the game's own folder), not at the game's top.
    #[test]
    fn a_kirikiri_patch_beside_its_game() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Game");
        for (p, body) in [
            ("Lamp Street/LampStreet.exe", "MZ game"),
            ("Lamp Street/data.xp3", "XP3 data"),
            ("Lamp Street/savedata/x.ksd", "save"),
        ] {
            let f = game.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, body).unwrap();
        }
        let file = dir.path().join("lamp-patch.zip");
        zip_of(
            &file,
            &[
                ("Readme.txt", b"put these in the game".as_slice()),
                ("Lamp Street Patch/unencrypted.xp3", b"XP3 patch"),
                ("Lamp Street Patch/version.dll", b"MZ dll"),
                ("Lamp Street Patch/unencrypted/scenario.ks", b"text"),
            ],
        );
        patch(&file, &game, &Starts::Under(&|_| bail!("unused")), &[]).unwrap();
        let home = game.join("Lamp Street");
        assert_eq!(
            std::fs::read(home.join("unencrypted.xp3")).unwrap(),
            b"XP3 patch"
        );
        assert_eq!(std::fs::read(home.join("version.dll")).unwrap(), b"MZ dll");
        assert!(home.join("unencrypted/scenario.ks").is_file());
        assert!(home.join("data.xp3").is_file() && home.join("savedata/x.ksd").is_file());
        assert!(!game.join("Lamp Street Patch").exists() && !game.join("unencrypted.xp3").exists());
        assert!(!home.join("Readme.txt").exists(), "only the .xp3 folder's");

        // (Put in whole before, by an earlier Ichioshi: that copy taken
        // out, the patch beside the program again.)
        let whole = game.join("Lamp Street Patch");
        std::fs::create_dir_all(whole.join("unencrypted")).unwrap();
        std::fs::write(whole.join("unencrypted.xp3"), "XP3 patch").unwrap();
        std::fs::write(whole.join("version.dll"), "MZ dll").unwrap();
        std::fs::write(whole.join("unencrypted/scenario.ks"), "text").unwrap();
        patch(&file, &game, &Starts::Under(&|_| bail!("unused")), &[]).unwrap();
        assert!(!whole.exists());
        assert!(home.join("unencrypted.xp3").is_file() && home.join("version.dll").is_file());
    }

    /// A Ren'Py game's launcher, not its copies under lib (which, started
    /// by themselves, can't find the game's script), however deep the game
    /// is, and even when a copy is bigger, nearer the top or better named.
    #[test]
    fn a_renpy_games_launcher() {
        let dir = tempfile::tempdir().unwrap();
        let put = |root: &Path, files: &[(&str, usize)]| {
            for (p, n) in files {
                let f = root.join(p);
                std::fs::create_dir_all(f.parent().unwrap()).unwrap();
                std::fs::write(&f, vec![b'M'; *n]).unwrap();
            }
        };
        let game = dir.path().join("a");
        put(
            &game,
            &[
                ("Lamp Street-1.0-pc/LampStreet.exe", 100),
                ("Lamp Street-1.0-pc/LampStreet.py", 10),
                ("Lamp Street-1.0-pc/LampStreet.sh", 10),
                ("Lamp Street-1.0-pc/lib/windows-i686/LampStreet.exe", 5000),
                (
                    "Lamp Street-1.0-pc/lib/py3-windows-x86_64/LampStreet.exe",
                    6000,
                ),
                ("Lamp Street-1.0-pc/renpy/main.py", 1),
                // (Another program, nearer the top and named like the game.)
                ("Lamp Street Manual.exe", 9000),
            ],
        );
        assert_eq!(
            guess_exe(&game, "Lamp Street"),
            Some(PathBuf::from("Lamp Street-1.0-pc/LampStreet.exe"))
        );
        // (No Ren'Py here: as before.)
        let other = dir.path().join("b");
        put(
            &other,
            &[("Game/NightTide.exe", 100), ("Game/data/x.bin", 1)],
        );
        assert_eq!(renpy_launcher(&other), None);
        assert_eq!(
            guess_exe(&other, "Night Tide"),
            Some(PathBuf::from("Game/NightTide.exe"))
        );
    }

    /// A RAR (as stores ship games) unpacked by Ichioshi itself, on the
    /// phone too: its folders, a Japanese name, over a file already there;
    /// and a game in parts (.part1.rar, .part2.rar…), unpacked from its
    /// first.
    #[test]
    fn a_rar_unpacked() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = rars::Builder::new(rars::ArchiveVersion::Rar50);
        b.add_bytes(
            b"Lamp Street/LampStreet.exe".to_vec(),
            b"MZ game".to_vec(),
            None,
            None,
        )
        .unwrap();
        b.add_bytes(
            "Lamp Street/data/はじめに.txt".as_bytes().to_vec(),
            "読んでね".as_bytes().to_vec(),
            None,
            None,
        )
        .unwrap();
        let archive = dir.path().join("LampStreet.rar");
        b.write_to_path(&archive, None).unwrap();
        assert_eq!(form_of(&archive).unwrap(), Form::Rar);
        let out = dir.path().join("out");
        std::fs::create_dir_all(out.join("Lamp Street")).unwrap();
        std::fs::write(out.join("Lamp Street/LampStreet.exe"), "old").unwrap();
        unpack(&archive, &out, &[]).unwrap();
        assert_eq!(
            std::fs::read(out.join("Lamp Street/LampStreet.exe")).unwrap(),
            b"MZ game"
        );
        assert_eq!(
            std::fs::read_to_string(out.join("Lamp Street/data/はじめに.txt")).unwrap(),
            "読んでね"
        );

        // (In parts: a body bigger than one part, stored, so it spans them.)
        let body: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut b = rars::Builder::new(rars::ArchiveVersion::Rar50)
            .store(true)
            .volume_size(Some(100_000));
        b.add_bytes(b"Night Tide/data.bin".to_vec(), body.clone(), None, None)
            .unwrap();
        let first = dir.path().join("NightTide.part1.rar");
        let parts = b
            .write_volumes_to_path(&first, false, &rars::WriterResources::default(), None)
            .unwrap();
        assert!(parts.len() >= 3, "{parts:?}");
        assert!(parts[0].ends_with("NightTide.part01.rar"), "{parts:?}");
        let out = dir.path().join("parts");
        unpack(&parts[0], &out, &[]).unwrap();
        assert_eq!(
            std::fs::read(out.join("Night Tide/data.bin")).unwrap(),
            body
        );
    }

    /// A RAR unpacked as the phone's shared storage lets it be: each file
    /// written where it goes and nothing else asked of the storage (no
    /// hidden folder beside it, its dates and permissions left as they come,
    /// so a file the archive calls read-only can still be patched over), its
    /// names as rars' own unpacking gives them (an older Japanese RAR's
    /// Shift-JIS ones too).
    #[test]
    fn a_rar_unpacked_as_a_phone_lets_it() {
        let dir = tempfile::tempdir().unwrap();
        let old = rars::Timestamp::from_unix_seconds(1_000_000_000);
        let mut b = rars::Builder::new(rars::ArchiveVersion::Rar50);
        b.add_directory(b"Lamp Street/data".to_vec(), Some(old), None)
            .unwrap();
        b.add_bytes(
            b"Lamp Street/Lamp.exe".to_vec(),
            b"MZ game".to_vec(),
            Some(old),
            None,
        )
        .unwrap();
        // (Read-only, as Windows marks it; and as Unix does.)
        b.set_dos_attributes(b"Lamp Street/Lamp.exe", 0x21).unwrap();
        b.add_bytes(
            b"Lamp Street/data/script.txt".to_vec(),
            b"lines".to_vec(),
            Some(old),
            Some(0o444),
        )
        .unwrap();
        let modern = dir.path().join("Lamp.rar");
        b.write_to_path(&modern, None).unwrap();

        // (Its name in Shift-JIS: "ランプ通り/はじめにお読みください.txt".)
        let mut b = rars::Builder::new(rars::ArchiveVersion::Rar29);
        let folder = b"\x83\x89\x83\x93\x83\x76\x92\xca\x82\xe8".as_slice();
        let readme = b"\x82\xcd\x82\xb6\x82\xdf\x82\xc9\x82\xa8\x93\xc7\x82\xdd\x82\xad\x82\xbe\x82\xb3\x82\xa2.txt"
            .as_slice();
        b.add_bytes(
            [folder, b"\\", readme].concat(),
            b"read me".to_vec(),
            Some(old),
            None,
        )
        .unwrap();
        b.add_bytes(
            [folder, b"\\Night.exe"].concat(),
            b"MZ night".to_vec(),
            Some(old),
            None,
        )
        .unwrap();
        let legacy = dir.path().join("Night.rar");
        b.write_to_path(&legacy, None).unwrap();

        let relative = |root: &Path| -> Vec<(PathBuf, Vec<u8>)> {
            (files_in(root).into_iter())
                .map(|f| {
                    let data = std::fs::read(&f).unwrap();
                    (f.strip_prefix(root).unwrap().to_owned(), data)
                })
                .collect()
        };
        for (i, archive) in [&modern, &legacy].into_iter().enumerate() {
            let ours = dir.path().join(format!("ours{i}"));
            unpack(archive, &ours, &[]).unwrap_or_else(|e| panic!("{e:#}"));
            // (Nothing beside the game: no hidden folder of rars' own.)
            let top: Vec<String> = (std::fs::read_dir(&ours).unwrap().flatten())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            assert_eq!(top.len(), 1, "{top:?}");
            // (As rars' own unpacking names and fills them.)
            let theirs = dir.path().join(format!("theirs{i}"));
            let volumes = rar_volumes(archive, None).unwrap();
            let mut read = rar_options(None);
            read.legacy_name_encoding = rars::detect_volume_legacy_name_encoding(&volumes);
            rars::extract_volumes_to_dir(
                &volumes,
                &theirs,
                &rars::ExtractDirOptions::default().with_read_options(read),
            )
            .unwrap();
            assert_eq!(relative(&ours), relative(&theirs));
        }
        let ours = dir.path().join("ours0");
        for f in ["Lamp Street/Lamp.exe", "Lamp Street/data/script.txt"] {
            let meta = std::fs::metadata(ours.join(f)).unwrap();
            assert!(!meta.permissions().readonly(), "{f}");
            let year_2001 = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
            assert!(meta.modified().unwrap() > year_2001, "{f}");
        }
        assert_eq!(
            std::fs::read(
                dir.path()
                    .join("ours1/ランプ通り/はじめにお読みください.txt")
            )
            .unwrap(),
            b"read me"
        );
    }

    /// A game's RAR parts whose names don't say so ("download", "download
    /// (2)", in either order; their names hidden behind a password): named
    /// as RAR names them, by their headers, and opened. Named as a set
    /// already, or not a whole set: left as they are, and what's wrong
    /// said, not that it wants a password (its first part alone; a later
    /// part alone).
    #[test]
    fn a_games_parts_named_and_opened() {
        let dir = tempfile::tempdir().unwrap();
        let pw = ["wrong".to_owned(), "lamp.example".to_owned()];
        let body: Vec<u8> = (0..250_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut b = rars::Builder::new(rars::ArchiveVersion::Rar50)
            .password(Some(b"lamp.example".to_vec()))
            .header_encryption(true)
            .store(true)
            .volume_size(Some(100_000));
        b.add_bytes(b"Lamp Street/data.bin".to_vec(), body.clone(), None, None)
            .unwrap();
        std::fs::create_dir_all(dir.path().join("made")).unwrap();
        let made = b
            .write_volumes_to_path(
                &dir.path().join("made/Lamp.part1.rar"),
                false,
                &rars::WriterResources::default(),
                None,
            )
            .unwrap();
        assert_eq!(made.len(), 3, "{made:?}");
        let names = |files: &[PathBuf]| -> Vec<String> {
            (files.iter())
                .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        };
        // (As a host named them, the last first; a patch beside.)
        let dl = dir.path().join("dl");
        std::fs::create_dir_all(&dl).unwrap();
        let came: Vec<PathBuf> = ["download", "download (2)", "download (3)"]
            .iter()
            .map(|n| dl.join(n))
            .collect();
        for (to, from) in came.iter().zip([&made[2], &made[0], &made[1]]) {
            std::fs::copy(from, to).unwrap();
        }
        std::fs::write(dl.join("patch.zip"), b"PK\x05\x06").unwrap();
        let mut files = came.clone();
        files.push(dl.join("patch.zip"));
        let files = name_rar_parts(files, &pw);
        assert_eq!(
            names(&files),
            [
                "download (2).part3.rar",
                "download (2).part1.rar",
                "download (2).part2.rar",
                "patch.zip"
            ]
        );
        let out = dir.path().join("out");
        unpack(&files[1], &out, &pw).unwrap_or_else(|e| panic!("{e:#}"));
        assert_eq!(
            std::fs::read(out.join("Lamp Street/data.bin")).unwrap(),
            body
        );
        // (Named as a set already: as they are.)
        assert_eq!(name_rar_parts(made.clone(), &pw), made);

        // (Its parts named apart, the first's name ending as a part's:
        // after it.)
        let apart = dir.path().join("apart");
        std::fs::create_dir_all(&apart).unwrap();
        let apart_names = ["Lamp.part1.rar", "Lamp-b.rar", "Lamp-c.rar"];
        for (n, from) in apart_names.iter().zip(&made) {
            std::fs::copy(from, apart.join(n)).unwrap();
        }
        let files = apart_names.map(|n| apart.join(n));
        assert_eq!(
            names(&name_rar_parts(files.to_vec(), &pw)),
            ["Lamp.part1.rar", "Lamp.part2.rar", "Lamp.part3.rar"]
        );

        // (Its first part alone; a later part alone: left, and said.)
        let files: Vec<PathBuf> = [("one", 0, "Lamp.part1.rar"), ("two", 1, "Night.part2.rar")]
            .iter()
            .map(|(sub, i, n)| {
                let d = dir.path().join(sub);
                std::fs::create_dir_all(&d).unwrap();
                std::fs::copy(&made[*i], d.join(n)).unwrap();
                d.join(n)
            })
            .collect();
        for f in &files {
            assert_eq!(
                name_rar_parts(vec![f.clone()], &pw),
                std::slice::from_ref(f)
            );
        }
        let e = format!(
            "{:#}",
            unpack(&files[0], &dir.path().join("o1"), &pw).unwrap_err()
        );
        assert!(
            e.starts_with(
                "the password worked, but the archive couldn't be unpacked: this is the first part"
            ) && e.contains("other parts weren't next to it"),
            "{e}"
        );
        let e = format!(
            "{:#}",
            unpack(&files[1], &dir.path().join("o2"), &pw).unwrap_err()
        );
        assert!(e.contains("this is part 2 of a multi-part archive"), "{e}");
    }

    /// An archive with a password (as download sites post games): opened
    /// with the one that fits, tried in turn after none (7z's, RAR's with
    /// its names hidden too, and not); without the right one, said; one
    /// with none opened as it is, the passwords never tried.
    #[test]
    fn archives_with_passwords() {
        let dir = tempfile::tempdir().unwrap();
        let tried = ["wrong".to_owned(), "lamp.example".to_owned()];
        let src = dir.path().join("src");
        std::fs::create_dir_all(src.join("Lamp Street")).unwrap();
        std::fs::write(src.join("Lamp Street/LampStreet.exe"), "MZ game").unwrap();
        let seven = dir.path().join("LampStreet.7z");
        sevenz_rust2::compress_to_path_encrypted(&src, &seven, "lamp.example".into()).unwrap();
        let rar = |name: &str, hidden: bool| {
            let mut b = rars::Builder::new(rars::ArchiveVersion::Rar50)
                .password(Some(b"lamp.example".to_vec()))
                .header_encryption(hidden);
            b.add_bytes(
                b"Lamp Street/LampStreet.exe".to_vec(),
                b"MZ game".to_vec(),
                None,
                None,
            )
            .unwrap();
            let at = dir.path().join(name);
            b.write_to_path(&at, None).unwrap();
            at
        };
        let archives = [seven, rar("Hidden.rar", true), rar("Shown.rar", false)];
        for (i, a) in archives.iter().enumerate() {
            let out = dir.path().join(format!("out{i}"));
            unpack(a, &out, &tried).unwrap_or_else(|e| panic!("{a:?}: {e:#}"));
            assert_eq!(
                std::fs::read(out.join("Lamp Street/LampStreet.exe")).unwrap(),
                b"MZ game",
                "{a:?}"
            );
            let none = dir.path().join(format!("none{i}"));
            let e = unpack(a, &none, &tried[..1]).unwrap_err();
            assert!(
                format!("{e:#}").contains("the one Ichioshi tried didn't work"),
                "{a:?}: {e:#}"
            );
            assert!(unpack(a, &none, &[]).is_err(), "{a:?}");
        }
        // (One without a password: as it is.)
        let plain = dir.path().join("Plain.7z");
        sevenz_rust2::compress_to_path(&src, &plain).unwrap();
        let out = dir.path().join("plain");
        unpack(&plain, &out, &tried).unwrap();
        assert!(out.join("Lamp Street/LampStreet.exe").is_file());
    }
}
