use std::sync::Arc;

use ahash::{HashMap, HashMapExt};
use compact_str::{CompactString, ToCompactString, format_compact};

use crate::{Result, config::MirrorOpts, error::MirsError, metadata::release::FileEntry};

use super::{
    FilePath, IndexFileEntryIterator, diff_index_file::DiffIndexFile, packages_file::PackagesFile,
    sources_file::SourcesFile, sum_file::SumFile,
};

pub trait CanonicalMetadata {
    fn extension(&self) -> Option<PackageExtension>;
    fn canonical_path(&self) -> FilePath;
    fn inner(&self) -> &MetadataFile;
}

#[derive(Debug)]
pub enum MetadataFile {
    Packages(FilePath),
    Sources(FilePath),
    DiffIndex(FilePath),
    SumFile(FilePath),
    Other(FilePath),
}

impl CanonicalMetadata for MetadataFile {
    fn extension(&self) -> Option<PackageExtension> {
        self.path().extension().map(PackageExtension::from)
    }

    fn canonical_path(&self) -> FilePath {
        match self {
            MetadataFile::Sources(file_path) | MetadataFile::Packages(file_path) => {
                let stem = file_path.file_stem();
                let parent = file_path.parent().unwrap_or("");
                FilePath(format_compact!("{parent}/{stem}"))
            }
            MetadataFile::SumFile(file_path) => {
                let path = file_path.parent().unwrap();
                FilePath(path.to_compact_string())
            }
            MetadataFile::DiffIndex(file_path) | MetadataFile::Other(file_path) => {
                file_path.clone()
            }
        }
    }

    fn inner(&self) -> &MetadataFile {
        self
    }
}

pub struct MetadataPair(pub MetadataFile, pub FileEntry);

impl CanonicalMetadata for MetadataPair {
    fn extension(&self) -> Option<PackageExtension> {
        self.0.extension()
    }

    fn canonical_path(&self) -> FilePath {
        self.0.canonical_path()
    }

    fn inner(&self) -> &MetadataFile {
        &self.0
    }
}

impl MetadataFile {
    pub fn path(&self) -> &FilePath {
        match self {
            MetadataFile::Packages(file_path)
            | MetadataFile::Sources(file_path)
            | MetadataFile::DiffIndex(file_path)
            | MetadataFile::SumFile(file_path)
            | MetadataFile::Other(file_path) => file_path,
        }
    }

    pub fn path_mut(&mut self) -> &mut FilePath {
        match self {
            MetadataFile::Packages(file_path)
            | MetadataFile::Sources(file_path)
            | MetadataFile::DiffIndex(file_path)
            | MetadataFile::SumFile(file_path)
            | MetadataFile::Other(file_path) => file_path,
        }
    }

    pub fn prefix_with(&mut self, prefix: &str) {
        let prefix = FilePath(prefix.to_compact_string());

        let s = self.path_mut();

        *s = prefix.join(s.as_str());
    }

    pub fn is_index(&self) -> bool {
        !matches!(self, Self::Other(_))
    }

    pub fn exists(&self) -> bool {
        self.path().exists()
    }

    pub fn into_reader_with_opts(
        self,
        opts: &MirrorOpts,
    ) -> Result<Box<dyn IndexFileEntryIterator>> {
        match &self {
            MetadataFile::Packages(..) => {
                PackagesFile::build(self, opts.filter.clone(), opts.num_pkg_versions)
            }
            MetadataFile::Sources(..) => SourcesFile::build(self),
            MetadataFile::DiffIndex(..) => DiffIndexFile::build(self),
            MetadataFile::SumFile(..) => SumFile::build(self),
            MetadataFile::Other(file_path) => Err(MirsError::NonIndexFileBuild {
                path: file_path.to_owned(),
            }),
        }
    }

    pub fn into_reader(self) -> Result<Box<dyn IndexFileEntryIterator>> {
        match &self {
            MetadataFile::Packages(..) => PackagesFile::build(self, Arc::default(), None),
            MetadataFile::Sources(..) => SourcesFile::build(self),
            MetadataFile::DiffIndex(..) => DiffIndexFile::build(self),
            MetadataFile::SumFile(..) => SumFile::build(self),
            MetadataFile::Other(file_path) => Err(MirsError::NonIndexFileBuild {
                path: file_path.to_owned(),
            }),
        }
    }
}

impl AsRef<str> for MetadataFile {
    fn as_ref(&self) -> &str {
        self.path().as_str()
    }
}

impl AsRef<FilePath> for MetadataFile {
    fn as_ref(&self) -> &FilePath {
        self.path()
    }
}

impl From<CompactString> for MetadataFile {
    fn from(value: CompactString) -> Self {
        let value = FilePath(value);

        if is_packages_file(&value) {
            return MetadataFile::Packages(value);
        }

        if is_sources_file(&value) {
            return MetadataFile::Sources(value);
        }

        if is_diff_index_file(&value) {
            return MetadataFile::DiffIndex(value);
        }

        if is_debian_installer_sumfile(&value) {
            return MetadataFile::SumFile(value);
        }

        MetadataFile::Other(value)
    }
}

pub fn is_packages_file(path: &FilePath) -> bool {
    path.file_stem() == "Packages"
}

pub fn is_diff_index_file(path: &FilePath) -> bool {
    path.file_stem() == "Index"
}

pub fn is_debian_installer_sumfile(path: &FilePath) -> bool {
    path.file_stem().ends_with("SUMS") && path.parent().unwrap_or("").contains("installer-")
}

pub fn is_sources_file(path: &FilePath) -> bool {
    path.file_stem() == "Sources"
}

pub fn deduplicate_metadata<T>(vec: Vec<T>) -> Vec<T>
where
    T: CanonicalMetadata,
{
    let mut map: HashMap<FilePath, T> = HashMap::new();

    for meta in vec {
        let canonical = meta.canonical_path();

        match &meta.inner() {
            MetadataFile::Packages(..) | MetadataFile::Sources(..) => {
                if let Some(old) = map.get_mut(&canonical) {
                    if meta.extension() >= old.extension() {
                        *old = meta;
                    }

                    continue;
                }
            }
            MetadataFile::SumFile(sum_file) => {
                if let Some(current) = map.get_mut(&canonical) {
                    let MetadataFile::SumFile(current_file) = current.inner() else {
                        panic!("implementation error; non-sumfile being compared to sumfile")
                    };

                    if is_sumfile_preferred(current_file.file_name(), sum_file.file_name()) {
                        *current = meta;
                    }

                    continue;
                }
            }
            MetadataFile::DiffIndex(..) | MetadataFile::Other(..) => (),
        }

        map.insert(canonical, meta);
    }

    map.into_values().collect()
}

fn is_sumfile_preferred(old: &str, new: &str) -> bool {
    matches!((old, new), (_, "SHA512SUMS" | "SHA256SUMS"))
}

#[derive(PartialEq)]
pub enum PackageExtension {
    Gz,
    Xz,
    Bz2,
    Other(CompactString),
}

impl From<&str> for PackageExtension {
    fn from(value: &str) -> Self {
        match value {
            "xz" => PackageExtension::Xz,
            "bz2" => PackageExtension::Bz2,
            "gz" => PackageExtension::Gz,
            _ => PackageExtension::Other(value.to_compact_string()),
        }
    }
}

impl PackageExtension {
    pub fn preferrence(&self) -> u8 {
        match self {
            PackageExtension::Gz => 5,
            PackageExtension::Xz => 10,
            PackageExtension::Bz2 => 2,
            PackageExtension::Other(_) => 0,
        }
    }
}

impl PartialOrd for PackageExtension {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        self.preferrence().partial_cmp(&other.preferrence())
    }
}
