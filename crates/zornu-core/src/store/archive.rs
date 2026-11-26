use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs::{self, File},
    io::{self, Read, Seek, Write},
    path::Path,
};

use rusqlite::{Connection, OptionalExtension};
use semver::{Version, VersionReq};
use tempfile::NamedTempFile;
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};
use zornu_types::{AssetUid, ImportReport, PackageBundle, SafeRelPath};

use super::{
    AssetStore, METADATA_LIMIT, Result, StoreError, existing_directory, indexed,
    package::{Package, Tree, snapshot},
    package_path, publish, scan,
};

const ENTRY_LIMIT: usize = 100_000;
const EXPANDED_LIMIT: u64 = 256 << 30;

fn account_bytes(remaining: &mut u64, size: u64) -> Result<()> {
    *remaining = remaining
        .checked_sub(size)
        .ok_or(StoreError::Layout("归档解压超过 256 GiB"))?;
    Ok(())
}

impl AssetStore {
    /// 导出主资产和本库可用的传递依赖。目标文件创建成功时一次性可见。
    pub fn export_archive(&mut self, uid: &AssetUid, destination: &Path) -> Result<PackageBundle> {
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .canonicalize()?;
        if parent.starts_with(&self.root) {
            return Err(StoreError::UnsafePath);
        }
        self.staged(|db, root, stage| {
            let mut output = NamedTempFile::new_in(parent)?;
            let mut zip = ZipWriter::new(output.as_file_mut());
            let mut todo = vec![uid.clone()];
            let mut visited = HashSet::new();
            let mut portable_uids = HashSet::new();
            let mut packages = Vec::new();
            let mut members = 1;
            let mut remaining = EXPANDED_LIMIT;
            while let Some(next) = todo.pop() {
                if !visited.insert(next.clone()) {
                    continue;
                }
                let path = package_path(root, &next)?;
                let saved: Option<String> = db
                    .query_row(
                        "SELECT content_hash FROM assets WHERE uid=?",
                        [next.as_str()],
                        |r| r.get(0),
                    )
                    .optional()?;
                let exists_on_disk = existing_directory(&path)?;
                let Some(saved) = saved else {
                    if &next == uid {
                        return Err(StoreError::MissingAsset(next));
                    }
                    continue;
                };
                if !exists_on_disk {
                    return Err(StoreError::ContentConflict(next));
                }
                if !portable_uids.insert(next.as_str().to_lowercase()) {
                    return Err(StoreError::Layout("归档中的资产版本路径重名"));
                }
                let p = Package::verify(snapshot(&path, stage.join("export"))?)?;
                if p.receipt.uid != next || p.receipt.content_hash != saved {
                    return Err(StoreError::ContentConflict(next));
                }
                members += p.tree.entries.len();
                if members > ENTRY_LIMIT {
                    return Err(StoreError::Layout("归档条目过多"));
                }
                write_package(&mut zip, &p, &mut remaining)?;
                todo.extend(p.dependencies().cloned());
                fs::remove_dir_all(&p.tree.path)?;
                packages.push(p.receipt);
            }
            let bundle = PackageBundle {
                root: uid.clone(),
                packages,
            };
            let header = serde_json::to_vec(&bundle)?;
            if header.len() as u64 > METADATA_LIMIT {
                return Err(StoreError::Layout("归档清单过大"));
            }
            account_bytes(&mut remaining, header.len() as u64)?;
            zip.start_file("bundle.json", SimpleFileOptions::default())?;
            zip.write_all(&header)?;
            zip.finish()?;
            output.as_file().sync_all()?;
            output.persist_noclobber(destination).map_err(|e| e.error)?;
            Ok(bundle)
        })
    }

    /// 宿主传入已探测的运行时版本；包内的命令和入口不参与环境探测。
    pub fn import_archive(
        &mut self,
        source: &Path,
        runtimes: &BTreeMap<String, Version>,
    ) -> Result<ImportReport> {
        self.staged(|db, root, stage| {
            let (bundle, packages) = unpack(File::open(source)?, stage)?;
            let report = availability(db, root, bundle, &packages, runtimes)?;
            publish(db, root, stage, &packages)?;
            Ok(report)
        })
    }
}

fn write_package<W: Write + Seek>(
    zip: &mut ZipWriter<W>,
    p: &Package,
    remaining: &mut u64,
) -> Result<()> {
    let prefix = format!("packages/{}/{}/", p.manifest.id, p.manifest.version);
    for (name, digest) in &p.tree.entries {
        let member = format!("{prefix}{name}");
        let options = SimpleFileOptions::default();
        if digest.is_none() {
            zip.add_directory(format!("{member}/"), options)?;
        } else {
            let mut file = File::open(p.tree.path.join(name))?;
            let meta = file.metadata()?;
            account_bytes(remaining, meta.len())?;
            #[cfg(unix)]
            let options = options.unix_permissions(
                std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o777,
            );
            zip.start_file(
                member,
                options.large_file(meta.len() >= u64::from(u32::MAX)),
            )?;
            io::copy(&mut file, zip)?;
        }
    }
    Ok(())
}

fn unpack(file: File, stage: &Path) -> Result<(PackageBundle, Vec<Package>)> {
    let mut zip = ZipArchive::new(file)?;
    if zip.len() > ENTRY_LIMIT || zip.has_duplicate_names() {
        return Err(StoreError::Layout("归档条目过多或重名"));
    }
    let bundle: PackageBundle = {
        let mut header = zip.by_name("bundle.json")?;
        let mut bytes = Vec::new();
        scan::copy((&mut header).take(METADATA_LIMIT + 1), &mut bytes)?;
        if bytes.len() as u64 > METADATA_LIMIT {
            return Err(StoreError::Layout("归档清单过大"));
        }
        scan::metadata(&bytes)?
    };
    if bundle.packages.len() >= zip.len() {
        return Err(StoreError::Layout("归档中的资产目录不完整"));
    }
    let mut trees = BTreeMap::new();
    let mut folders = HashSet::from(["packages".to_owned()]);
    for (n, receipt) in bundle.packages.iter().enumerate() {
        let (id, version) = receipt.uid.parts();
        folders.insert(format!("packages/{id}"));
        folders.insert(format!("packages/{id}/{version}"));
        if trees
            .insert(
                format!("{id}/{version}"),
                Tree::new(stage.join(n.to_string()))?,
            )
            .is_some()
        {
            return Err(StoreError::Layout("归档清单重复声明资产"));
        }
    }
    if !bundle.packages.iter().any(|p| p.uid == bundle.root) {
        return Err(StoreError::Layout("归档缺少主资产"));
    }
    extract_members(&mut zip, &mut trees, &folders)?;
    let mut packages = Vec::new();
    for receipt in &bundle.packages {
        let (id, version) = receipt.uid.parts();
        let tree = trees
            .remove(&format!("{id}/{version}"))
            .expect("unique declared package");
        let p = Package::verify(tree)?;
        if p.receipt != *receipt {
            return Err(StoreError::ContentConflict(receipt.uid.clone()));
        }
        packages.push(p);
    }
    Ok((bundle, packages))
}

fn extract_members(
    zip: &mut ZipArchive<File>,
    trees: &mut BTreeMap<String, Tree>,
    folders: &HashSet<String>,
) -> Result<()> {
    let mut seen = HashSet::new();
    let mut remaining = EXPANDED_LIMIT;
    for i in 0..zip.len() {
        let mut member = zip.by_index(i)?;
        let raw = member.name()?.into_owned();
        scan::check(raw.as_bytes())?;
        let safe: SafeRelPath = raw.parse()?;
        let name = safe.as_str().trim_end_matches('/');
        let mode = member.unix_mode().unwrap_or(0);
        account_bytes(&mut remaining, member.size())?;
        if !matches!(mode & 0o170000, 0 | 0o040000 | 0o100000) || !seen.insert(name.to_lowercase())
        {
            return Err(StoreError::UnsafePath);
        }
        if name == "bundle.json" {
            continue;
        }
        if member.is_dir() && folders.contains(name) {
            continue;
        }
        let short = name
            .strip_prefix("packages/")
            .ok_or(StoreError::Layout("归档条目位于资产目录外"))?;
        let mut parts = short.splitn(3, '/');
        let (Some(id), Some(version), Some(rel)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(StoreError::Layout("归档条目缺少资产版本或文件名"));
        };
        let tree = trees
            .get_mut(&format!("{id}/{version}"))
            .ok_or(StoreError::Layout("归档包含未声明的资产"))?;
        if member.is_dir() {
            tree.directory(rel)?;
        } else {
            let size = member.size();
            let mut limited = (&mut member).take(size + 1);
            tree.file(rel, &mut limited, mode & 0o111 != 0)?;
            if limited.limit() != 1 {
                return Err(StoreError::Layout("归档条目长度不符"));
            }
        }
    }
    Ok(())
}

fn runtime_present(requirement: &str, runtimes: &BTreeMap<String, Version>) -> bool {
    let req = requirement.trim();
    let split = req
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .unwrap_or(req.len());
    let (name, constraint) = req.split_at(split);
    let constraint = constraint.trim();
    let normalized = constraint
        .strip_prefix("==")
        .map(|rest| format!("={}", rest.trim_start()));
    let spec = normalized.as_deref().unwrap_or(constraint);
    runtimes
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .is_some_and(|(_, v)| {
            spec.is_empty() || VersionReq::parse(spec).is_ok_and(|r| r.matches(v))
        })
}

fn availability(
    db: &Connection,
    root: &Path,
    bundle: PackageBundle,
    packages: &[Package],
    runtimes: &BTreeMap<String, Version>,
) -> Result<ImportReport> {
    let included: HashSet<_> = bundle.packages.iter().map(|r| &r.uid).collect();
    let mut missing_assets = BTreeMap::new();
    let mut missing_runtimes = BTreeSet::new();
    let mut missing_providers = BTreeSet::new();
    for p in packages {
        for uid in p.dependencies() {
            if !included.contains(uid)
                && (!indexed(db, uid)? || !existing_directory(&package_path(root, uid)?)?)
            {
                missing_assets.insert(uid.as_str(), uid.clone());
            }
        }
        for req in p
            .lock
            .runtimes
            .iter()
            .chain(p.manifest.requirements.iter().flat_map(|r| &r.runtimes))
        {
            if !runtime_present(req, runtimes) {
                missing_runtimes.insert(req.clone());
            }
        }
        if let Some(auth) = &p.manifest.auth {
            let configured: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM credential_providers WHERE provider=? AND status IN ('configured','verified'))",
                [&auth.provider], |r| r.get(0))?;
            if !configured {
                missing_providers.insert(auth.provider.clone());
            }
        }
    }
    Ok(ImportReport {
        bundle,
        missing_assets: missing_assets.into_values().collect(),
        missing_runtimes: missing_runtimes.into_iter().collect(),
        missing_providers: missing_providers.into_iter().collect(),
    })
}
