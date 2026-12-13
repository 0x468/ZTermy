use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, S_OK,
};
use windows::Win32::System::Ole::{DROPEFFECT, IDropSource, IDropSource_Impl};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MK_RBUTTON, MODIFIERKEYS_FLAGS};
use windows::core::{BOOL, HRESULT, implement};

#[implement(IDropSource)]
pub(crate) struct DropSource {
    pub(crate) cancel: crate::CancellationToken,
    pub(super) released: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[allow(non_snake_case)]
impl IDropSource_Impl for DropSource_Impl {
    fn QueryContinueDrag(&self, escape_pressed: BOOL, key_state: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape_pressed.as_bool() || key_state.contains(MK_RBUTTON) || self.cancel.is_cancelled()
        {
            return DRAGDROP_S_CANCEL;
        }

        if !key_state.contains(MK_LBUTTON) {
            self.released
                .store(true, std::sync::atomic::Ordering::Relaxed);
            return DRAGDROP_S_DROP;
        }

        S_OK
    }

    fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_drop_source() {
        let _source: IDropSource = DropSource {
            cancel: crate::CancellationToken::new(),
            released: Default::default(),
        }
        .into();
    }
}
