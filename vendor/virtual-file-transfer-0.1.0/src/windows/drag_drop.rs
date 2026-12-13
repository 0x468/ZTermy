use super::OleContext;
use super::drop_source::DropSource;
use super::error::{from_hresult, from_windows_error};
use super::{FileGroup, data_object::DataObject};

use crate::transfer::{TransferCompletion, TransferHandle, TransferRequest, TransferStatus};
use crate::{CancellationToken, PlatformErrorKind, Result};

use std::sync::Arc;

use windows::Win32::Foundation::{DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, E_FAIL};
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_NONE, DoDragDrop, IDropSource};
use windows::Win32::UI::Shell::IDataObjectAsyncCapability;
use windows::core::{ComObject, Error as WindowsError};

pub(crate) fn begin_drag(request: TransferRequest) -> Result<TransferHandle> {
    let TransferRequest {
        files,
        cancellation: token,
    } = request;
    run_drag(token, |token, completion| {
        DataObject::new(files, token, Some(completion))
    })
}

/// Enters OLE immediately. Load descriptors once on the first request after release,
/// retaining their order (or the failure) across subsequent requests.
pub fn begin_deferred_drag(
    token: CancellationToken,
    load: impl FnOnce() -> Option<FileGroup> + Send + Sync + 'static,
) -> Result<TransferHandle> {
    run_drag(token, |token, completion| {
        Ok(DataObject::deferred(
            Box::new(load),
            token,
            Some(completion),
        ))
    })
}

fn run_drag(
    token: CancellationToken,
    create: impl FnOnce(CancellationToken, Arc<TransferCompletion>) -> Result<DataObject>,
) -> Result<TransferHandle> {
    let _ole = OleContext::new()
        .map_err(|error| from_windows_error(PlatformErrorKind::InitializationFailed, error))?;
    let completion = Arc::new(TransferCompletion::new());
    let object = ComObject::new(create(token.clone(), completion.clone())?);

    let data_object: IDataObject = object.to_interface();
    let async_capability: IDataObjectAsyncCapability = object.to_interface();

    let drop_source: IDropSource = DropSource {
        cancel: token.clone(),
        released: object.get().released.clone(),
    }
    .into();
    let mut effect = DROPEFFECT_NONE;

    unsafe { async_capability.SetAsyncMode(true) }
        .map_err(|error| from_windows_error(PlatformErrorKind::TransferFailed, error))?;

    let result = unsafe { DoDragDrop(&data_object, &drop_source, DROPEFFECT_COPY, &mut effect) };

    let in_operation = unsafe { async_capability.InOperation() }
        .map(|value| value.as_bool())
        .unwrap_or(false);
    if !in_operation {
        let cleanup_result = object.get().finish_without_async();

        let status = if result == DRAGDROP_S_CANCEL {
            TransferStatus::Cancelled
        } else if result == DRAGDROP_S_DROP {
            TransferStatus::Dropped
        } else {
            TransferStatus::Failed
        };

        let record_result = completion.record_if_pending(status);

        cleanup_result
            .map_err(|error| from_windows_error(PlatformErrorKind::TransferFailed, error))?;

        record_result.map_err(|_| {
            from_windows_error(
                PlatformErrorKind::TransferFailed,
                WindowsError::from(E_FAIL),
            )
        })?;
    }

    if result.is_err() {
        return Err(from_hresult(PlatformErrorKind::TransferFailed, result));
    }

    Ok(TransferHandle::new(completion, token))
}
