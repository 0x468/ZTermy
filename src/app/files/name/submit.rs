use russh_sftp::{
    client::{SftpSession, error::Error},
    protocol::{SftpString, StatusCode},
};
use ztermy::ssh::{Connection, edit};

use super::super::{directory::Directory, sort::Order};

#[derive(Clone)]
pub(super) enum Operation {
    Rename(usize, SftpString),
    File,
    Folder,
}

pub(super) enum Outcome {
    Opened(Directory),
    Created(edit::Created),
    Renamed(usize),
    Rejected(String),
    Unreadable,
    Unconfirmed,
}

impl Operation {
    pub(super) async fn submit(
        self,
        connection: &Connection,
        sftp: &SftpSession,
        path: SftpString,
        order: Order,
    ) -> Outcome {
        let result = match &self {
            Self::Rename(index, from) => edit::rename(connection, sftp, from, &path)
                .await
                .map(|()| Outcome::Renamed(*index)),
            Self::File => edit::create(sftp, &path).await.map(Outcome::Created),
            Self::Folder => match sftp.create_dir(&path).await {
                Ok(()) => {
                    return match Directory::read(sftp, path, order).await {
                        Ok(dir) => Outcome::Opened(dir),
                        Err(_) => Outcome::Unreadable,
                    };
                }
                Err(error) => Err(error),
            },
        };
        let verb = match self {
            Self::Rename(..) => "重命名",
            Self::File => "创建文件",
            Self::Folder => "创建文件夹",
        };
        match result {
            Ok(outcome) => outcome,
            Err(Error::Status(status)) => match status.status_code {
                StatusCode::PermissionDenied => Outcome::Rejected(format!("没有权限{verb}")),
                StatusCode::NoSuchFile if matches!(self, Self::Rename(..)) => {
                    Outcome::Rejected("原名称不存在，请刷新".into())
                }
                StatusCode::NoSuchFile => Outcome::Rejected("上级目录不存在".into()),
                // OpenSSH uses the generic v3 failure for EEXIST. Only probe on failure.
                StatusCode::Failure if sftp.symlink_metadata(&path).await.is_ok() => {
                    Outcome::Rejected("名称已存在".into())
                }
                _ => Outcome::Rejected(format!("无法{verb} · {}", status.error_message)),
            },
            Err(_) => Outcome::Unconfirmed,
        }
    }
}
