use std::sync::Arc;

use ahash::{HashSet, HashSetExt};
use async_channel::{Receiver, Sender, bounded};
use tokio::{io::AsyncReadExt, sync::Mutex, task::JoinHandle};

use crate::{
    error::{MirsError, Result},
    metadata::{FilePath, IndexFileEntry, checksum::Checksum},
};

use super::progress::Progress;

#[derive(Clone)]
pub struct Verifier {
    sender: Sender<Arc<VerifyTask>>,
    _tasks: Arc<Vec<JoinHandle<()>>>,
    progress: Progress,
    verified_set: Arc<Mutex<HashSet<FilePath>>>,
}

impl Default for Verifier {
    fn default() -> Self {
        let (sender, _) = bounded(1);
        Self {
            sender,
            _tasks: Arc::default(),
            progress: Progress::default(),
            verified_set: Arc::default(),
        }
    }
}

impl Verifier {
    pub fn build(num_threads: u8, print: bool) -> Self {
        let (sender, receiver) = bounded(1024);

        let mut tasks = Vec::with_capacity(num_threads as usize);
        let progress = Progress::new();

        let verified_set = Arc::new(Mutex::new(HashSet::new()));

        for _ in 0..num_threads {
            let task_receiver: Receiver<Arc<VerifyTask>> = receiver.clone();
            let task_progress = progress.clone();

            let handle = tokio::spawn(async move {
                let mut buf = vec![0u8; 1024 * 1024];

                while let Ok(task) = task_receiver.recv().await {
                    let count = (task.paths.len() + 1) as u64;
                    match verify_file(&mut buf, task.clone(), |downloaded| {
                        task_progress.bytes.inc_success(downloaded);
                    })
                    .await
                    {
                        Ok(true) => task_progress.files.inc_success(count),
                        Ok(false) => {
                            task_progress.files.inc_failed(count);

                            if print {
                                println!("{}", task.primary_path);

                                for path in &task.paths {
                                    println!("{path}");
                                }
                            }
                        }
                        Err(MirsError::Io(e)) => {
                            if let std::io::ErrorKind::NotFound = e.kind() {
                                task_progress.files.inc_skipped(count);
                            } else {
                                task_progress.files.inc_failed(count);
                            }

                            if print {
                                println!("{}", task.primary_path);

                                for path in &task.paths {
                                    println!("{path}");
                                }
                            }
                        },
                        Err(_) => {
                            task_progress.files.inc_failed(count);

                            if print {
                                println!("{}", task.primary_path);

                                for path in &task.paths {
                                    println!("{path}");
                                }
                            }
                        }
                    }
                }
            });

            tasks.push(handle);
        }

        Self {
            sender,
            _tasks: Arc::new(tasks),
            progress,
            verified_set,
        }
    }

    pub async fn queue(&self, verify_task: Arc<VerifyTask>) -> Result<()> {
        {
            let mut verified_set = self.verified_set.lock().await;

            if verified_set.contains(&verify_task.primary_path) {
                return Ok(());
            }

            verified_set.insert(verify_task.primary_path.clone());
        }

        let count = (verify_task.paths.len() + 1) as u64;

        if let Some(size) = verify_task.size {
            self.progress.bytes.inc_total(size);
        }

        self.progress.files.inc_total(count);

        self.sender.send(verify_task).await?;

        Ok(())
    }

    pub fn progress(&self) -> Progress {
        self.progress.clone()
    }
}

async fn verify_file<F>(
    buf: &mut [u8],
    verify_task: Arc<VerifyTask>,
    mut progress_cb: F,
) -> Result<bool>
where
    F: FnMut(u64),
{
    if verify_task.size.is_none_or(|v| v > 0) {
        let mut file = tokio::fs::File::open(&verify_task.primary_path).await?;
        let mut hasher = verify_task.checksum.create_hasher();

        loop {
            match file.read(buf).await? {
                0 => break,
                n => {
                    progress_cb(n as u64);
                    hasher.consume(&buf[..n]);
                }
            }
        }

        let checksum = hasher.compute();

        if verify_task.checksum != checksum {
            return Ok(false);
        }
    }

    Ok(true)
}

#[derive(Debug)]
pub struct VerifyTask {
    pub size: Option<u64>,
    pub checksum: Checksum,
    pub primary_path: FilePath,
    pub paths: Vec<FilePath>,
}

impl TryFrom<IndexFileEntry> for VerifyTask {
    type Error = MirsError;

    fn try_from(value: IndexFileEntry) -> std::result::Result<Self, Self::Error> {
        Ok(Self {
            size: value.size,
            checksum: value.checksum.ok_or_else(|| MirsError::VerifyTask {
                path: FilePath(value.path.clone()),
            })?,
            primary_path: FilePath(value.path),
            paths: Vec::new(),
        })
    }
}
