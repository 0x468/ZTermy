use gpui_kit::{AssetSource, SharedString};

gpui_kit::assets::icon_assets!(
    AppIcons,
    [
        GripVertical,
        WholeWord,
        LockKeyhole,
        KeyRound,
        UserRound,
        Pencil,
        Terminal,
        Server,
        ServerPlus,
        FilePlus,
        FileCog,
        FileCode,
        FileTerminal,
        FileArchive,
        FileImage,
        FileKey,
        FolderPlus,
        FileUp,
        FileDown,
        FolderUp,
        LocateFixed,
        ArrowUpDown,
        ArrowLeftRight,
        CircleStop,
        Monitor,
        PanelsTopLeft,
        Tags,
        ChevronsDownUp,
        ListFilter,
        List,
        LayoutGrid,
        Mouse,
        SlidersHorizontal,
        SearchX,
        Pin,
        RotateCcw,
        RotateCcwClock
    ]
);

pub(super) struct AppAssets;

pub(super) const PIN_FILLED: &str = "icons/pin-filled.svg";

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> anyhow::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if path == PIN_FILLED {
            return Ok(Some(std::borrow::Cow::Borrowed(include_bytes!(
                "../../resources/icons/pin-filled.svg"
            ))));
        }
        if let Some(bytes) = AppIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(AppIcons.list(path)?);
        if PIN_FILLED.starts_with(path) {
            paths.push(PIN_FILLED.into());
        }
        paths.sort_unstable();
        Ok(paths)
    }
}
