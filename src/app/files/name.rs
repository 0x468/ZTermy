mod submit;

use gpui_kit::{
    component::{
        Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
    },
    *,
};
use russh_sftp::protocol::{FileType, SftpString};

use super::{Entry, Files, TransferNotice, directory::display_path};
use submit::{Operation, Outcome};

// While this editor owns the row, navigation, sorting and refresh are suspended.
pub(super) struct NameEdit {
    pub field: Entity<InputState>,
    operation: Operation,
    _events: Subscription,
    pending: Option<Task<()>>,
}

fn selected_len(name: &str, file: bool) -> usize {
    if file
        && let Some(dot) = name.rfind('.')
        && dot > 0
        && dot + 1 < name.len()
    {
        dot
    } else {
        name.len()
    }
}

fn name_error(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some("请输入名称")
    } else if matches!(name, "." | "..") || name.contains(['/', '\\']) {
        Some("请输入名称，不能使用路径")
    } else if name.contains(char::is_control) {
        Some("名称不能包含控制字符")
    } else {
        None
    }
}

impl NameEdit {
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    fn submission(&self, connected: bool, cx: &App) -> Option<SharedString> {
        let name = self.field.read(cx).value();
        (connected && !self.pending() && name_error(&name).is_none()).then_some(name)
    }

    pub fn editor(&self, connected: bool, cx: &Context<Files>) -> Div {
        let pending = self.pending();
        let (label, action, cancel) = match self.operation {
            Operation::Rename(..) => ("新名称", "重命名", "取消重命名"),
            Operation::File => ("文件名称", "创建并编辑", "取消新建文件"),
            Operation::Folder => ("文件夹名称", "创建并打开", "取消新建文件夹"),
        };
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.field)
                        .small()
                        .aria_label(label)
                        .disabled(pending),
                ),
            )
            .child(
                Button::new("submit-name")
                    .small()
                    .primary()
                    .label(action)
                    .loading(pending)
                    .disabled(self.submission(connected, cx).is_none())
                    .on_click(cx.listener(|files, _, window, cx| files.submit_name(window, cx))),
            )
            .child(
                Button::new("cancel-name")
                    .small()
                    .ghost()
                    .icon(IconName::Close)
                    .accessibility_label(cancel)
                    .tooltip("取消 · Esc")
                    .disabled(pending)
                    .on_click(cx.listener(|files, _, window, cx| files.cancel_name(window, cx))),
            )
    }
}

impl Files {
    pub(super) fn begin_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.single_selection() else {
            return;
        };
        if !self.can_write() {
            return;
        }
        // The next Shift selection starts from the rename target, even after Esc.
        self.navigation.marks.clear();
        self.navigation.selected = Some(index);
        self.reveal_selection();
        let entry = &self.entries[index];
        let name = display_path(&entry.name).into_owned();
        let len = selected_len(&name, entry.kind.is_file());
        let field = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let operation = Operation::Rename(index, self.path.join(&entry.name));
        self.edit_name(field.clone(), operation, window, cx);
        field.update(cx, |input, cx| input.set_selected_range(0..len, cx));
    }

    pub(super) fn begin_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("文件名称"));
        self.edit_name(field, Operation::File, window, cx);
    }

    pub(super) fn begin_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("文件夹名称"));
        self.edit_name(field, Operation::Folder, window, cx);
    }

    fn edit_name(
        &mut self,
        field: Entity<InputState>,
        operation: Operation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let events = cx.subscribe_in(
            &field,
            window,
            |files, field, event, window, cx| match event {
                InputEvent::PressEnter { .. } => files.submit_name(window, cx),
                InputEvent::Change => {
                    let value = field.read(cx).value();
                    files.listing_error = name_error(&value)
                        .filter(|_| !value.is_empty())
                        .map(str::to_owned);
                    cx.notify();
                }
                _ => {}
            },
        );
        self.listing_error = None;
        self.name_edit = Some(NameEdit {
            operation,
            field,
            _events: events,
            pending: None,
        });
        self.focus_content(window, cx);
        cx.notify();
    }

    pub(super) fn cancel_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.name_edit.take().unwrap();
        self.listing_error = None;
        if matches!(draft.operation, Operation::Rename(..)) {
            window.focus(&self.navigation.row, cx);
        } else {
            self.focus_content(window, cx);
        }
        cx.notify();
    }

    fn submit_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((draft, sftp)) = self.name_edit.as_mut().zip(self.sftp.clone()) else {
            return;
        };
        let Some(name) = draft.submission(!self.connection.is_closed(), cx) else {
            return;
        };
        if let Operation::Rename(index, _) = draft.operation
            && name.as_str() == display_path(&self.entries[index].name)
        {
            return self.cancel_name(window, cx);
        }
        let operation = draft.operation.clone();
        let path = self.path.join(name.as_bytes());
        self.listing_error = None;
        window.focus(&self.navigation.panel, cx);
        let order = self.columns.order;
        let connection = self.connection.clone();
        let job = self
            .runtime
            .spawn(async move { operation.submit(&connection, &sftp, path, order).await });
        // Hiding the panel cancels directory reads, never a submitted write.
        let owner = self.owner.clone();
        draft.pending = Some(cx.spawn_in(window, async move |view, cx| {
            let result = job.await.unwrap_or(Outcome::Unconfirmed);
            owner.update(view, cx, |files, window, cx| {
                let mut draft = files.name_edit.take().expect("the draft owns this task");
                cx.notify();
                let message = match result {
                    Outcome::Opened(dir) => {
                        files.keep_location();
                        let selection = files.leave_directory(&dir.path, None);
                        files.show_directory(dir, selection, window, cx);
                        return;
                    }
                    Outcome::Created(file) => {
                        let entry = Entry::new(
                            name.as_bytes().into(),
                            FileType::File,
                            file.size,
                            file.modified,
                        );
                        let index = files.insert_entry(entry, window, cx);
                        if files.navigation.row.is_focused(window) && window.is_window_active() {
                            files.edit_created(index, file.snapshot, window, cx);
                        }
                        return;
                    }
                    Outcome::Renamed(index) => {
                        files.renamed(index, name.as_bytes().into(), window, cx);
                        return;
                    }
                    Outcome::Rejected(message) => {
                        draft.pending = None;
                        files.name_edit = Some(draft);
                        message
                    }
                    Outcome::Unreadable => format!("{name} · 已创建，无法打开"),
                    Outcome::Unconfirmed => {
                        let verb = if matches!(draft.operation, Operation::Rename(..)) {
                            "重命名"
                        } else {
                            "创建"
                        };
                        format!("{name} · 未确认{verb}结果，请刷新")
                    }
                };
                files.listing_error = Some(message);
                if files.navigation.panel.is_focused(window) {
                    files.focus_content(window, cx);
                }
            });
        }));
        cx.notify();
    }

    fn renamed(
        &mut self,
        index: usize,
        name: SftpString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut entry = self.entries.remove(index);
        self.navigation
            .history
            .renamed(&self.path, &entry.name, &name, entry.kind.is_dir());
        entry.name = name;
        self.insert_entry(entry, window, cx);
    }

    fn insert_entry(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) -> usize {
        // A listed destination may have disappeared on the server since the last refresh.
        self.entries.retain(|other| other.name != entry.name);
        let index = self
            .entries
            .partition_point(|other| self.columns.order.compare(other.key(), entry.key()).is_lt());
        self.entries.insert(index, entry);
        if matches!(self.transfer_message, Some(TransferNotice::Error(_))) {
            self.transfer_message = None;
        }
        self.navigation.marks.clear();
        self.navigation.selected = Some(index);
        self.refilter(cx);
        if self
            .navigation
            .filter
            .as_ref()
            .is_some_and(|filter| !filter.includes(index))
        {
            self.navigation.filter = None;
        }
        self.reveal_selection();
        if self.navigation.panel.is_focused(window) {
            window.focus(&self.navigation.row, cx);
        }
        index
    }
}
