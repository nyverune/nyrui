//! Interactive TUI for Nysh exercising all Nyrui framework subsystems:
//! - [`Router<NyshRoute>`] for multi-view navigation (`Identities` <-> `Create`)
//! - [`DataTable<SshIdentity>`] with column sorting and row activation
//! - [`FormState<CreateIdentityInput>`] bound to [`TextInput`] fields with shared `Validate` rules
//! - [`OverlayManager`] delete confirmation modal with `trap_focus(true)` and focus restoration
//! - [`CommandPalette`] triggered via `Ctrl+P` with fuzzy filtering and live [`Keymap`] hints
//! - Reactive runtime [`Theme`] switcher (`Theme::dark()` <-> `Theme::light()`)
//! - Contextual [`StatusBar`] powered by `hints_from_keymap`

use crate::actions::{
    ActivateIdentity, ActivateIdentityInput, CreateIdentity, CreateIdentityInput, DeleteIdentity,
    DeleteIdentityInput, ListIdentities, ListIdentitiesInput,
};
use crate::domain::{ActivatedIdentity, DeletedIdentity, IdentityList, IdentityStore, SshIdentity};
use nyrui::crossterm::event;
use nyrui::prelude::*;
use nyrui::ratatui::backend::CrosstermBackend;
use nyrui::ratatui::buffer::Buffer;
use nyrui::ratatui::style::{Modifier, Style};
use nyrui::ratatui::widgets::{Block, Borders, Paragraph};
use nyrui::ratatui::{Frame, Terminal};
use std::cell::Cell;
use std::io;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

// -----------------------------------------------------------------------------
// 1. Typed Routes (`Router<NyshRoute>`) & Theme Mode
// -----------------------------------------------------------------------------

/// Application routes managed by [`Router<NyshRoute>`].
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Hash)]
pub enum NyshRoute {
    /// Main SSH identity table view (`/identities`).
    #[default]
    Identities,
    /// New SSH identity form view (`/identities/create`).
    Create,
}

impl NyshRoute {
    /// View scope identifier used for contextual [`KeyScope::View`] keymap bindings.
    #[inline]
    #[must_use]
    pub const fn view_scope(self) -> &'static str {
        match self {
            Self::Identities => "identities",
            Self::Create => "create",
        }
    }

    /// Human-readable route title shown in the application header.
    #[inline]
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Identities => "Identities",
            Self::Create => "Create Identity",
        }
    }
}

impl Routable for NyshRoute {
    fn render(&self) -> UiNode {
        match self {
            Self::Identities => UiNode::text("Identities"),
            Self::Create => UiNode::text("Create Identity"),
        }
    }

    fn view_name(&self) -> Option<&'static str> {
        Some(self.view_scope())
    }
}

/// Active theme preset toggled at runtime via `Signal<Theme>`.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub enum ThemeMode {
    /// Built-in dark semantic theme (`Theme::dark()`).
    #[default]
    Dark,
    /// Built-in light semantic theme (`Theme::light()`).
    Light,
}

impl ThemeMode {
    /// Returns the toggled [`ThemeMode`].
    #[inline]
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    /// Resolves this mode into its corresponding [`Theme`].
    #[inline]
    #[must_use]
    pub const fn to_theme(self) -> Theme {
        match self {
            Self::Dark => Theme::dark(),
            Self::Light => Theme::light(),
        }
    }

    /// Human-readable label shown in the header and status bar.
    #[inline]
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }
}

// -----------------------------------------------------------------------------
// 2. Contextual Keymap Shortcuts
// -----------------------------------------------------------------------------

/// Contextual keyboard shortcuts resolved through [`Keymap<NyshShortcut>`].
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum NyshShortcut {
    /// Opens the fuzzy [`CommandPalette`] (`Ctrl+P`).
    OpenPalette,
    /// Navigates to the identity creation form (`n` / `Ctrl+N`).
    CreateNew,
    /// Opens the delete confirmation modal for the selected identity (`d`).
    DeleteSelected,
    /// Activates the currently selected identity (`a`).
    ActivateSelected,
    /// Switches between Dark and Light themes at runtime (`t` / `Ctrl+T`).
    ToggleTheme,
    /// Submits the active creation form (`Ctrl+S`).
    SubmitForm,
    /// Returns from the creation view back to the identity list (`Esc`).
    BackToList,
    /// Quits the interactive TUI (`q` / `Ctrl+Q`).
    Quit,
}

impl NyshShortcut {
    /// Concise hint label displayed in the [`StatusBar`].
    #[inline]
    #[must_use]
    pub const fn hint_label(self) -> &'static str {
        match self {
            Self::OpenPalette => "Palette",
            Self::CreateNew => "New",
            Self::DeleteSelected => "Delete",
            Self::ActivateSelected => "Activate",
            Self::ToggleTheme => "Theme",
            Self::SubmitForm => "Save",
            Self::BackToList => "Back",
            Self::Quit => "Quit",
        }
    }
}

/// Builds Nysh's scoped [`Keymap<NyshShortcut>`].
#[must_use]
pub fn build_keymap() -> Keymap<NyshShortcut> {
    CommandPalette::default_keymap(NyshShortcut::OpenPalette)
        .bind_in(KeyScope::Global, "ctrl+t", NyshShortcut::ToggleTheme)
        .bind_in(KeyScope::Global, "ctrl+q", NyshShortcut::Quit)
        .bind_in(
            KeyScope::View(NyshRoute::Identities.view_scope()),
            "n",
            NyshShortcut::CreateNew,
        )
        .bind_in(
            KeyScope::View(NyshRoute::Identities.view_scope()),
            "d",
            NyshShortcut::DeleteSelected,
        )
        .bind_in(
            KeyScope::View(NyshRoute::Identities.view_scope()),
            "a",
            NyshShortcut::ActivateSelected,
        )
        .bind_in(
            KeyScope::View(NyshRoute::Identities.view_scope()),
            "t",
            NyshShortcut::ToggleTheme,
        )
        .bind_in(
            KeyScope::View(NyshRoute::Identities.view_scope()),
            "q",
            NyshShortcut::Quit,
        )
        .bind_in(
            KeyScope::View(NyshRoute::Create.view_scope()),
            "ctrl+s",
            NyshShortcut::SubmitForm,
        )
        .bind_in(
            KeyScope::View(NyshRoute::Create.view_scope()),
            "esc",
            NyshShortcut::BackToList,
        )
}

// -----------------------------------------------------------------------------
// 3. Focusable Modal Button & Delete Confirmation Modal (`OverlayManager`)
// -----------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct ModalButtonProps {
    label: SharedStr,
    danger: bool,
    on_press: Option<Callback<()>>,
}

impl Props for ModalButtonProps {
    fn props_eq(&self, other: &Self) -> bool {
        self.label == other.label && self.danger == other.danger
    }
}

#[derive(Debug)]
struct ModalButtonComponent {
    focused: bool,
    on_press: Option<Callback<()>>,
}

impl Component for ModalButtonComponent {
    type Props = ModalButtonProps;
    type Message = ();

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self {
            focused: false,
            on_press: props.on_press.clone(),
        }
    }

    fn update_props(
        &mut self,
        new_props: &Self::Props,
        _ctx: &mut ComponentContext<Self>,
    ) -> ShouldRender {
        self.on_press = new_props.on_press.clone();
        ShouldRender::Yes
    }

    fn on_focus(&mut self, ctx: &mut ComponentContext<Self>) {
        self.focused = true;
        ctx.invalidate();
    }

    fn on_blur(&mut self, ctx: &mut ComponentContext<Self>) {
        self.focused = false;
        ctx.invalidate();
    }

    fn on_event(
        &mut self,
        event: &UiEvent,
        phase: EventPhase,
        _ctx: &mut ComponentContext<Self>,
    ) -> EventPropagation {
        if phase != EventPhase::Target {
            return EventPropagation::Continue;
        }
        if let UiEvent::Key(key) = event
            && matches!(key.code, KeyCode::Enter | KeyCode::Char(' '))
        {
            if let Some(cb) = &self.on_press {
                cb.emit(());
            }
            return EventPropagation::Stop;
        }
        EventPropagation::Continue
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let theme = ctx.theme();
        let style = if self.focused {
            if props.danger {
                Style::default()
                    .fg(theme.palette.bg_primary)
                    .bg(theme.palette.danger)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
                    .fg(theme.palette.bg_primary)
                    .bg(theme.palette.accent)
                    .add_modifier(Modifier::BOLD)
            }
        } else if props.danger {
            Style::default().fg(theme.palette.danger)
        } else {
            Style::default().fg(theme.palette.fg_primary)
        };
        let label = if self.focused {
            format!("[> {} <]", props.label)
        } else {
            format!("[ {} ]", props.label)
        };
        TextNode::new(label)
            .style(style)
            .constraint(Constraint::Length(20))
            .into_node()
    }
}

fn modal_button(label: &'static str, danger: bool, on_press: Callback<()>) -> UiNode {
    let mut desc = ComponentDescriptor::of::<ModalButtonComponent>(
        ModalButtonProps {
            label: SharedStr::Static(label),
            danger,
            on_press: Some(on_press),
        },
        NodeKey::Explicit(Key::from(label)),
    );
    desc.focus.focusable = Some(true);
    desc.constraint = Some(Constraint::Length(20));
    UiNode::Component(desc)
}

#[derive(Clone, Debug)]
struct DeleteConfirmModalProps {
    identity_id: SharedStr,
    on_confirm: Callback<()>,
    on_cancel: Callback<()>,
}

impl Props for DeleteConfirmModalProps {
    fn props_eq(&self, other: &Self) -> bool {
        self.identity_id == other.identity_id
    }
}

#[derive(Debug)]
struct DeleteConfirmModal {
    on_confirm: Callback<()>,
    on_cancel: Callback<()>,
}

impl Component for DeleteConfirmModal {
    type Props = DeleteConfirmModalProps;
    type Message = ();

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        Self {
            on_confirm: props.on_confirm.clone(),
            on_cancel: props.on_cancel.clone(),
        }
    }

    fn update_props(
        &mut self,
        new_props: &Self::Props,
        _ctx: &mut ComponentContext<Self>,
    ) -> ShouldRender {
        self.on_confirm = new_props.on_confirm.clone();
        self.on_cancel = new_props.on_cancel.clone();
        ShouldRender::Yes
    }

    fn on_event(
        &mut self,
        event: &UiEvent,
        _phase: EventPhase,
        _ctx: &mut ComponentContext<Self>,
    ) -> EventPropagation {
        if let UiEvent::Key(key) = event {
            match key.code {
                KeyCode::Char('y' | 'Y') => {
                    self.on_confirm.emit(());
                    return EventPropagation::Stop;
                }
                KeyCode::Char('n' | 'N') => {
                    self.on_cancel.emit(());
                    return EventPropagation::Stop;
                }
                _ => {}
            }
        }
        EventPropagation::Continue
    }

    fn render(&self, props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let theme = ctx.theme();
        let border_style = Style::default()
            .fg(theme.palette.danger)
            .bg(theme.palette.bg_elevated);
        let body_style = Style::default()
            .fg(theme.palette.fg_primary)
            .bg(theme.palette.bg_elevated);
        let id_label = props.identity_id.clone();

        Column::new()
            .child_with(
                Constraint::Length(1),
                TextNode::new(" Confirm Identity Deletion ")
                    .style(border_style.add_modifier(Modifier::BOLD)),
            )
            .child_with(
                Constraint::Length(1),
                TextNode::new(format!(" Delete SSH identity `{id_label}`?")).style(body_style),
            )
            .child_with(
                Constraint::Length(1),
                TextNode::new(" Tab switches buttons • Enter confirms • Esc cancels")
                    .style(Style::default().fg(theme.palette.fg_muted)),
            )
            .child_with(
                Constraint::Length(1),
                Row::new()
                    .spacing(2)
                    .child(modal_button(
                        "Confirm Delete",
                        true,
                        props.on_confirm.clone(),
                    ))
                    .child(modal_button("Cancel", false, props.on_cancel.clone())),
            )
            .into_node()
    }
}

// -----------------------------------------------------------------------------
// 4. Root Nysh TUI Component (`NyshApp`)
// -----------------------------------------------------------------------------

/// Shared observable handle updated by [`NyshApp`] for driver inspection without downcasting.
#[derive(Clone, Debug, Default)]
pub struct NyshAppStatus {
    route: Rc<Cell<NyshRoute>>,
    theme_mode: Rc<Cell<ThemeMode>>,
    should_quit: Rc<Cell<bool>>,
}

impl NyshAppStatus {
    /// Returns the currently active [`NyshRoute`].
    #[inline]
    #[must_use]
    pub fn current_route(&self) -> NyshRoute {
        self.route.get()
    }

    /// Returns the currently active [`ThemeMode`].
    #[inline]
    #[must_use]
    pub fn theme_mode(&self) -> ThemeMode {
        self.theme_mode.get()
    }

    /// Returns `true` once the user requested exit (`q` / `Ctrl+Q`).
    #[inline]
    #[must_use]
    pub fn should_quit(&self) -> bool {
        self.should_quit.get()
    }
}

/// Props for [`NyshApp`].
#[derive(Clone, Debug, Default)]
pub struct NyshAppProps {
    /// Initial identity snapshot shown on first render before async refresh completes.
    pub initial_identities: Vec<SshIdentity>,
    /// Initial theme preset.
    pub initial_theme: ThemeMode,
    /// Shared status handle updated when route, theme, or quit state changes.
    pub status: NyshAppStatus,
}

impl Props for NyshAppProps {
    fn props_eq(&self, other: &Self) -> bool {
        self.initial_identities == other.initial_identities
            && self.initial_theme == other.initial_theme
    }
}

/// Messages processed by [`NyshApp::update`].
#[derive(Debug)]
pub enum NyshMsg {
    /// Dispatches [`ListIdentities`] against [`AppContext`].
    RefreshList,
    /// Handles completion of [`ListIdentities`].
    ListLoaded(Result<IdentityList, AppError>),
    /// Updates the selected row index from [`DataTable`].
    SelectRow(usize),
    /// Activates the row at `index` (from [`DataTable::on_activate`] or shortcut).
    ActivateIndex(usize),
    /// Activates the currently selected identity.
    ActivateSelected,
    /// Handles completion of [`ActivateIdentity`].
    ActivateFinished(Result<ActivatedIdentity, AppError>),
    /// Pushes [`NyshRoute::Create`] onto the [`Router`].
    OpenCreateView,
    /// Returns to [`NyshRoute::Identities`] via [`Router`].
    BackToList,
    /// Updates a create form field value.
    SetName(String),
    /// Updates the `provider` form field.
    SetProvider(String),
    /// Updates the `host` form field.
    SetHost(String),
    /// Updates the `email` form field.
    SetEmail(String),
    /// Validates [`FormState<CreateIdentityInput>`] and dispatches [`CreateIdentity`].
    SubmitCreate,
    /// Handles completion of [`CreateIdentity`].
    CreateFinished(Result<SshIdentity, AppError>),
    /// Opens the focus-trapping delete confirmation modal via [`OverlayManager`].
    OpenDeleteModal,
    /// Confirms deletion of the pending identity via [`DeleteIdentity`].
    ConfirmDelete,
    /// Dismisses the delete confirmation modal.
    CancelDelete,
    /// Handles completion of [`DeleteIdentity`].
    DeleteFinished(Result<DeletedIdentity, AppError>),
    /// Opens the [`CommandPalette`] overlay (`Ctrl+P`).
    OpenPalette,
    /// Toggles between Dark and Light themes at runtime via `Signal<Theme>`.
    ToggleTheme,
    /// Marks the TUI loop ready to exit.
    Quit,
}

/// Root interactive component for Nysh.
#[derive(Debug)]
pub struct NyshApp {
    router: Router<NyshRoute>,
    identities: Vec<SshIdentity>,
    selected_index: usize,
    form: FormState<CreateIdentityInput>,
    theme_mode: ThemeMode,
    status_message: SharedStr,
    delete_modal: Option<(OverlayId, String)>,
    palette_overlay: Option<OverlayId>,
    keymap: Keymap<NyshShortcut>,
    should_quit: bool,
    status: NyshAppStatus,
}

impl NyshApp {
    /// Returns the currently active [`NyshRoute`].
    #[inline]
    #[must_use]
    pub fn current_route(&self) -> NyshRoute {
        *self.router.current()
    }

    /// Returns the active [`ThemeMode`].
    #[inline]
    #[must_use]
    pub const fn theme_mode(&self) -> ThemeMode {
        self.theme_mode
    }

    /// Returns `true` once the user requested exit (`q` / `Ctrl+Q`).
    #[inline]
    #[must_use]
    pub const fn should_quit(&self) -> bool {
        self.should_quit
    }

    fn selected_identity(&self) -> Option<&SshIdentity> {
        self.identities.get(self.selected_index)
    }

    fn clamp_selection(&mut self) {
        if self.identities.is_empty() {
            self.selected_index = 0;
        } else if self.selected_index >= self.identities.len() {
            self.selected_index = self.identities.len() - 1;
        }
    }

    fn open_command_palette(&mut self, ctx: &mut ComponentContext<Self>) {
        let on_create = ctx.callback(|()| NyshMsg::OpenCreateView);
        let on_delete = ctx.callback(|()| NyshMsg::OpenDeleteModal);
        let on_activate = ctx.callback(|()| NyshMsg::ActivateSelected);
        let on_refresh = ctx.callback(|()| NyshMsg::RefreshList);
        let on_theme = ctx.callback(|()| NyshMsg::ToggleTheme);
        let on_back = ctx.callback(|()| NyshMsg::BackToList);

        let mut registry = CommandRegistry::new()
            .with_action::<CreateIdentity>("Create SSH Identity", on_create)
            .with_action::<DeleteIdentity>("Delete Selected Identity", on_delete)
            .with_action::<ActivateIdentity>("Activate Selected Identity", on_activate)
            .with_action::<ListIdentities>("Refresh Identity List", on_refresh)
            .with_command(
                CommandEntry::new("theme.toggle", "Toggle Theme (Dark / Light)")
                    .category("Appearance")
                    .description("Switch Nysh semantic theme at runtime")
                    .keywords(["dark", "light", "color", "theme"])
                    .on_execute(on_theme),
            )
            .with_command(
                CommandEntry::new("nav.identities", "Go to Identity List")
                    .category("Navigation")
                    .on_execute(on_back),
            );

        registry.attach_keymap_hints(&self.keymap, |shortcut| match shortcut {
            NyshShortcut::OpenPalette => "palette.open",
            NyshShortcut::CreateNew => CreateIdentity::ID,
            NyshShortcut::DeleteSelected => DeleteIdentity::ID,
            NyshShortcut::ActivateSelected => ActivateIdentity::ID,
            NyshShortcut::ToggleTheme => "theme.toggle",
            NyshShortcut::SubmitForm => "form.submit",
            NyshShortcut::BackToList => "nav.identities",
            NyshShortcut::Quit => "app.quit",
        });

        let overlay_id = CommandPalette::from_registry(registry)
            .title("Nysh Command Palette")
            .placeholder("Type a command or action...")
            .open(&ctx.overlays());
        self.palette_overlay = Some(overlay_id);
    }

    fn open_delete_confirmation(&mut self, ctx: &mut ComponentContext<Self>) {
        let Some(selected) = self.selected_identity() else {
            self.status_message = SharedStr::Static("No identity selected to delete");
            return;
        };

        let target_id = selected.id.clone();
        let on_confirm = ctx.callback(|()| NyshMsg::ConfirmDelete);
        let on_cancel = ctx.callback(|()| NyshMsg::CancelDelete);

        let modal_node = UiNode::Component(ComponentDescriptor::of::<DeleteConfirmModal>(
            DeleteConfirmModalProps {
                identity_id: SharedStr::from(target_id.clone()),
                on_confirm,
                on_cancel,
            },
            NodeKey::Explicit(Key::from("delete-confirm-modal")),
        ));

        let config = ModalConfig::new()
            .trap_focus(true)
            .auto_focus(true)
            .close_on_escape(true)
            .backdrop(true)
            .clear_background(true)
            .width(Constraint::Length(56))
            .height(Constraint::Length(6))
            .alignment(Alignment::CENTER);

        let overlay_id = ctx.overlays().open_modal(config, modal_node);
        self.delete_modal = Some((overlay_id, target_id));
        self.status_message = SharedStr::Static("Confirm deletion in modal");
    }

    fn render_header(&self, theme: &Theme) -> UiNode {
        let header_style = Style::default()
            .fg(theme.palette.accent)
            .bg(theme.palette.bg_surface)
            .add_modifier(Modifier::BOLD);
        let route_text = format!(
            " NYSH • {} [/{}] • Theme: {} • {} identities ",
            self.router.current().title(),
            self.router.current().view_scope(),
            self.theme_mode.label(),
            self.identities.len()
        );
        TextNode::new(route_text)
            .style(header_style)
            .constraint(Constraint::Length(1))
            .into_node()
    }

    fn render_identities_view(&self, ctx: &RenderContext<Self>, theme: &Theme) -> UiNode {
        let rows: Rc<[SshIdentity]> = self.identities.clone().into();
        let on_select = ctx.callback(NyshMsg::SelectRow);
        let on_activate = ctx.callback(NyshMsg::ActivateIndex);

        let table = DataTable::new(rows)
            .column(
                TableColumn::new("active", "ACT", Constraint::Length(4)).accessor(
                    |item: &SshIdentity| SharedStr::Static(if item.active { "*" } else { "-" }),
                ),
            )
            .column(
                TableColumn::new("id", "ID", Constraint::Length(18))
                    .accessor(|item: &SshIdentity| SharedStr::from(item.id.clone()))
                    .sort_by_key(|item: &SshIdentity| item.id.clone()),
            )
            .column(
                TableColumn::new("provider", "PROVIDER", Constraint::Length(10))
                    .accessor(|item: &SshIdentity| SharedStr::from(item.provider.clone()))
                    .sort_by_key(|item: &SshIdentity| item.provider.clone()),
            )
            .column(
                TableColumn::new("host", "HOST", Constraint::Length(22))
                    .accessor(|item: &SshIdentity| SharedStr::from(item.host.clone())),
            )
            .column(
                TableColumn::new("email", "EMAIL", Constraint::Min(18))
                    .accessor(|item: &SshIdentity| SharedStr::from(item.email.clone())),
            )
            .selected(self.selected_index)
            .on_select(on_select)
            .on_activate(on_activate)
            .key("identities-table")
            .constraint(Constraint::Min(5));

        let active_summary = self.identities.iter().find(|item| item.active).map_or_else(
            || String::from(" Active agent identity: (none)"),
            |item| format!(" Active agent identity: {} ({})", item.id, item.host),
        );

        Column::new()
            .spacing(1)
            .child_with(
                Constraint::Length(1),
                TextNode::new(active_summary).style(Style::default().fg(theme.palette.success)),
            )
            .child_with(Constraint::Min(5), table)
            .into_node()
    }

    fn render_form_field(&self, spec: FormFieldSpec<'_>, theme: &Theme) -> UiNode {
        let mut col = Column::new()
            .child_with(
                Constraint::Length(1),
                TextNode::new(format!(" {}", spec.label))
                    .style(Style::default().fg(theme.palette.fg_primary)),
            )
            .child_with(
                Constraint::Length(1),
                TextInput::new()
                    .value(spec.value)
                    .placeholder(spec.placeholder)
                    .on_change(spec.on_change)
                    .on_submit(spec.on_submit)
                    .key(spec.key),
            );

        if let Some(err) = spec.error {
            col = col.child_with(
                Constraint::Length(1),
                TextNode::new(format!("   ! {err}"))
                    .style(Style::default().fg(theme.palette.danger)),
            );
        }
        col.into_node()
    }

    fn render_create_view(&self, ctx: &RenderContext<Self>, theme: &Theme) -> UiNode {
        let vals = self.form.values();
        let submit_cb = ctx.callback(|_: String| NyshMsg::SubmitCreate);

        let name_field = self.render_form_field(
            FormFieldSpec {
                key: "field-name",
                label: "Name:",
                placeholder: "e.g. Deploy Bot",
                value: &vals.name,
                error: self.form.first_field_error("name"),
                on_change: ctx.callback(NyshMsg::SetName),
                on_submit: submit_cb.clone(),
            },
            theme,
        );
        let provider_field = self.render_form_field(
            FormFieldSpec {
                key: "field-provider",
                label: "Provider:",
                placeholder: "e.g. github, gitlab",
                value: &vals.provider,
                error: self.form.first_field_error("provider"),
                on_change: ctx.callback(NyshMsg::SetProvider),
                on_submit: submit_cb.clone(),
            },
            theme,
        );
        let host_field = self.render_form_field(
            FormFieldSpec {
                key: "field-host",
                label: "SSH Host:",
                placeholder: "e.g. github.com-deploy",
                value: &vals.host,
                error: self.form.first_field_error("host"),
                on_change: ctx.callback(NyshMsg::SetHost),
                on_submit: submit_cb.clone(),
            },
            theme,
        );
        let email_field = self.render_form_field(
            FormFieldSpec {
                key: "field-email",
                label: "Email:",
                placeholder: "e.g. bot@acme.example",
                value: &vals.email,
                error: self.form.first_field_error("email"),
                on_change: ctx.callback(NyshMsg::SetEmail),
                on_submit: submit_cb,
            },
            theme,
        );

        let mut col = Column::new()
            .child_with(
                Constraint::Length(1),
                TextNode::new(
                    " Create New SSH Identity (Ctrl+S or Enter to submit, Esc to cancel)",
                )
                .style(Style::default().fg(theme.palette.info)),
            )
            .child_with(Constraint::Length(3), name_field)
            .child_with(Constraint::Length(3), provider_field)
            .child_with(Constraint::Length(3), host_field)
            .child_with(Constraint::Length(3), email_field);

        if let Some(form_err) = self.form.form_error() {
            col = col.child_with(
                Constraint::Length(1),
                TextNode::new(format!(" Form error: {form_err}"))
                    .style(Style::default().fg(theme.palette.danger)),
            );
        }

        col.into_node()
    }
}

struct FormFieldSpec<'a> {
    key: &'static str,
    label: &'static str,
    placeholder: &'static str,
    value: &'a str,
    error: Option<&'a str>,
    on_change: Callback<String>,
    on_submit: Callback<String>,
}

impl Component for NyshApp {
    type Props = NyshAppProps;
    type Message = NyshMsg;

    fn create(props: &Self::Props, _ctx: &mut ComponentContext<Self>) -> Self {
        let form = FormState::new(CreateIdentityInput::default())
            .with_trigger(ValidationTrigger::OnSubmit)
            .with_fields(&["name", "provider", "host", "email"]);

        props.status.route.set(NyshRoute::Identities);
        props.status.theme_mode.set(props.initial_theme);
        props.status.should_quit.set(false);

        Self {
            router: Router::new(NyshRoute::Identities),
            identities: props.initial_identities.clone(),
            selected_index: 0,
            form,
            theme_mode: props.initial_theme,
            status_message: SharedStr::Static("Ready"),
            delete_modal: None,
            palette_overlay: None,
            keymap: build_keymap(),
            should_quit: false,
            status: props.status.clone(),
        }
    }

    fn on_mount(&mut self, ctx: &mut ComponentContext<Self>) {
        ctx.set_theme(self.theme_mode.to_theme());
        drop(ctx.dispatch::<ListIdentities>(
            ListIdentitiesInput { provider: None },
            NyshMsg::ListLoaded,
        ));
    }

    fn update(&mut self, msg: Self::Message, ctx: &mut ComponentContext<Self>) -> ShouldRender {
        match msg {
            NyshMsg::RefreshList => {
                drop(ctx.dispatch::<ListIdentities>(
                    ListIdentitiesInput { provider: None },
                    NyshMsg::ListLoaded,
                ));
                self.status_message = SharedStr::Static("Refreshing identities...");
                ShouldRender::Yes
            }
            NyshMsg::ListLoaded(Ok(list)) => {
                self.identities = list.identities;
                self.clamp_selection();
                ShouldRender::Yes
            }
            NyshMsg::ListLoaded(Err(err)) => {
                self.status_message = SharedStr::from(format!("Load failed: {err}"));
                ShouldRender::Yes
            }
            NyshMsg::SelectRow(idx) => {
                self.selected_index = idx;
                self.clamp_selection();
                ShouldRender::Yes
            }
            NyshMsg::ActivateIndex(idx) => {
                self.selected_index = idx;
                self.clamp_selection();
                if let Some(target) = self.selected_identity() {
                    let id = target.id.clone();
                    drop(ctx.dispatch::<ActivateIdentity>(
                        ActivateIdentityInput { id: id.clone() },
                        NyshMsg::ActivateFinished,
                    ));
                    self.status_message = SharedStr::from(format!("Activating `{id}`..."));
                }
                ShouldRender::Yes
            }
            NyshMsg::ActivateSelected => {
                if let Some(target) = self.selected_identity() {
                    let id = target.id.clone();
                    drop(ctx.dispatch::<ActivateIdentity>(
                        ActivateIdentityInput { id: id.clone() },
                        NyshMsg::ActivateFinished,
                    ));
                    self.status_message = SharedStr::from(format!("Activating `{id}`..."));
                } else {
                    self.status_message = SharedStr::Static("No identity selected");
                }
                ShouldRender::Yes
            }
            NyshMsg::ActivateFinished(Ok(activated)) => {
                self.status_message =
                    SharedStr::from(format!("Activated `{}`", activated.identity.id));
                drop(ctx.dispatch::<ListIdentities>(
                    ListIdentitiesInput { provider: None },
                    NyshMsg::ListLoaded,
                ));
                ShouldRender::Yes
            }
            NyshMsg::ActivateFinished(Err(err)) => {
                self.status_message = SharedStr::from(format!("Activate error: {err}"));
                ShouldRender::Yes
            }
            NyshMsg::OpenCreateView => {
                self.form.reset();
                let _ = self.router.push(NyshRoute::Create);
                self.status.route.set(*self.router.current());
                self.status_message = SharedStr::Static("Creating new identity");
                ShouldRender::Yes
            }
            NyshMsg::BackToList => {
                if *self.router.current() != NyshRoute::Identities {
                    if self.router.back().is_unchanged() {
                        let _ = self.router.replace(NyshRoute::Identities);
                    }
                    self.status.route.set(*self.router.current());
                    self.status_message = SharedStr::Static("Returned to identities");
                }
                ShouldRender::Yes
            }
            NyshMsg::SetName(val) => {
                self.form
                    .set_field("name", |v| &v.name, |v| &mut v.name, val);
                ShouldRender::Yes
            }
            NyshMsg::SetProvider(val) => {
                self.form
                    .set_field("provider", |v| &v.provider, |v| &mut v.provider, val);
                ShouldRender::Yes
            }
            NyshMsg::SetHost(val) => {
                self.form
                    .set_field("host", |v| &v.host, |v| &mut v.host, val);
                ShouldRender::Yes
            }
            NyshMsg::SetEmail(val) => {
                self.form
                    .set_field("email", |v| &v.email, |v| &mut v.email, val);
                ShouldRender::Yes
            }
            NyshMsg::SubmitCreate => match self.form.submit() {
                Ok(valid_input) => {
                    let input = valid_input.clone();
                    drop(ctx.dispatch::<CreateIdentity>(input, NyshMsg::CreateFinished));
                    self.status_message = SharedStr::Static("Creating identity...");
                    ShouldRender::Yes
                }
                Err(_) => {
                    self.status_message =
                        SharedStr::Static("Please fix validation errors before submitting");
                    ShouldRender::Yes
                }
            },
            NyshMsg::CreateFinished(Ok(created)) => {
                self.form.reset();
                let _ = self.router.replace(NyshRoute::Identities);
                self.status.route.set(*self.router.current());
                self.status_message = SharedStr::from(format!("Created `{}`", created.id));
                drop(ctx.dispatch::<ListIdentities>(
                    ListIdentitiesInput { provider: None },
                    NyshMsg::ListLoaded,
                ));
                ShouldRender::Yes
            }
            NyshMsg::CreateFinished(Err(err)) => {
                if !self.form.apply_app_error(&err) {
                    self.form
                        .set_form_error(Some(SharedStr::from(err.to_string())));
                }
                self.status_message = SharedStr::from(format!("Create failed: {err}"));
                ShouldRender::Yes
            }
            NyshMsg::OpenDeleteModal => {
                self.open_delete_confirmation(ctx);
                ShouldRender::Yes
            }
            NyshMsg::ConfirmDelete => {
                if let Some((overlay_id, target_id)) = self.delete_modal.take() {
                    ctx.overlays().close(overlay_id);
                    drop(ctx.dispatch::<DeleteIdentity>(
                        DeleteIdentityInput {
                            id: target_id.clone(),
                        },
                        NyshMsg::DeleteFinished,
                    ));
                    self.status_message = SharedStr::from(format!("Deleting `{target_id}`..."));
                }
                ShouldRender::Yes
            }
            NyshMsg::CancelDelete => {
                if let Some((overlay_id, _)) = self.delete_modal.take() {
                    ctx.overlays().close(overlay_id);
                }
                self.status_message = SharedStr::Static("Deletion cancelled");
                ShouldRender::Yes
            }
            NyshMsg::DeleteFinished(Ok(deleted)) => {
                self.status_message = SharedStr::from(format!("Deleted `{}`", deleted.id));
                drop(ctx.dispatch::<ListIdentities>(
                    ListIdentitiesInput { provider: None },
                    NyshMsg::ListLoaded,
                ));
                ShouldRender::Yes
            }
            NyshMsg::DeleteFinished(Err(err)) => {
                self.status_message = SharedStr::from(format!("Delete failed: {err}"));
                ShouldRender::Yes
            }
            NyshMsg::OpenPalette => {
                self.open_command_palette(ctx);
                ShouldRender::Yes
            }
            NyshMsg::ToggleTheme => {
                self.theme_mode = self.theme_mode.toggled();
                self.status.theme_mode.set(self.theme_mode);
                ctx.set_theme(self.theme_mode.to_theme());
                self.status_message =
                    SharedStr::from(format!("Theme switched to {}", self.theme_mode.label()));
                ShouldRender::Yes
            }
            NyshMsg::Quit => {
                self.should_quit = true;
                self.status.should_quit.set(true);
                ShouldRender::No
            }
        }
    }

    fn render(&self, _props: &Self::Props, ctx: &RenderContext<Self>) -> UiNode {
        let theme = ctx.theme();
        let active_route = *self.router.current();

        let body = match active_route {
            NyshRoute::Identities => self.render_identities_view(ctx, &theme),
            NyshRoute::Create => self.render_create_view(ctx, &theme),
        };

        let resolve_ctx = KeyResolveContext {
            active_view: Some(active_route.view_scope()),
            has_overlay: false,
            has_component: false,
            is_editing_text: active_route == NyshRoute::Create,
        };

        let status = StatusBar::new()
            .left(self.status_message.clone())
            .right(format!("Theme: {}", self.theme_mode.label()))
            .from_keymap(&self.keymap, resolve_ctx, |shortcut| {
                SharedStr::Static(shortcut.hint_label())
            })
            .key("nysh-status-bar")
            .constraint(Constraint::Length(1));

        let border_title = format!(" Nysh SSH Identity Manager ({}) ", active_route.title());
        let frame_bar = CanvasDraw::new(move |frame: &mut Frame<'_>, area: Rect| {
            let block = Block::default()
                .borders(Borders::TOP)
                .title(border_title.as_str());
            frame.render_widget(Paragraph::new("").block(block), area);
        })
        .constraint(Constraint::Length(1));

        Column::new()
            .child_with(Constraint::Length(1), self.render_header(&theme))
            .child_with(Constraint::Length(1), frame_bar)
            .child_with(Constraint::Min(6), body)
            .child_with(Constraint::Length(1), status)
            .into_node()
    }
}

// -----------------------------------------------------------------------------
// 5. Shared TUI Driver (Interactive Crossterm + Headless TestBackend Harness)
// -----------------------------------------------------------------------------

/// Deterministic driver wrapping a mounted [`NyshApp`] inside a [`Runtime`], shared by
/// both interactive terminal mode and headless `TestBackend` integration tests.
pub struct NyshTuiDriver {
    /// Underlying Nyrui runtime arena, reactivity graph, focus manager, and overlays.
    pub runtime: Runtime,
    /// Root [`NodeId`] of the mounted [`NyshApp`] component.
    pub root: NodeId,
    status: NyshAppStatus,
    keymap: Keymap<NyshShortcut>,
    renderer: RatatuiRenderer,
}

impl std::fmt::Debug for NyshTuiDriver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NyshTuiDriver")
            .field("root", &self.root)
            .field("route", &self.status.current_route())
            .field("theme_mode", &self.status.theme_mode())
            .field("overlay_count", &self.runtime.overlays.len())
            .finish()
    }
}

impl NyshTuiDriver {
    /// Mounts [`NyshApp`] into a fresh [`Runtime`] bound to `app_ctx`.
    #[must_use]
    pub fn new(app_ctx: Arc<AppContext>, initial_theme: ThemeMode) -> Self {
        let initial_identities = app_ctx
            .service::<IdentityStore>()
            .and_then(|store| store.list(None).ok())
            .unwrap_or_default();

        let mut runtime = Runtime::new()
            .with_app_context(app_ctx)
            .with_theme(initial_theme.to_theme());

        let status = NyshAppStatus::default();
        let desc = ComponentDescriptor::of::<NyshApp>(
            NyshAppProps {
                initial_identities,
                initial_theme,
                status: status.clone(),
            },
            NodeKey::Explicit(Key::from("nysh-root")),
        );
        let root = runtime.mount_root(desc);
        runtime.flush();

        Self {
            runtime,
            root,
            status,
            keymap: build_keymap(),
            renderer: RatatuiRenderer::new(),
        }
    }

    /// Returns the currently active [`NyshRoute`].
    #[inline]
    #[must_use]
    pub fn current_route(&self) -> NyshRoute {
        self.status.current_route()
    }

    /// Returns the currently active [`ThemeMode`].
    #[inline]
    #[must_use]
    pub fn theme_mode(&self) -> ThemeMode {
        self.status.theme_mode()
    }

    /// Returns `true` if the application requested exit.
    #[must_use]
    pub fn should_quit(&self) -> bool {
        self.status.should_quit()
    }

    /// Enqueues a [`NyshMsg`] directly to [`NyshApp`] and flushes reconciliation.
    pub fn send_msg(&mut self, msg: NyshMsg) {
        self.runtime.send_message(self.root, msg);
        self.runtime.flush();
    }

    /// Drains completed async `ctx.dispatch` messages from the runtime channel and flushes.
    pub fn drain_async(&mut self) -> usize {
        let processed = self.runtime.process_async_messages();
        self.runtime.flush();
        processed
    }

    /// Yields briefly on the Tokio runtime to let spawned actions complete, then drains messages.
    pub async fn settle_async(&mut self) {
        for _ in 0..8 {
            tokio::task::yield_now().await;
            self.drain_async();
        }
    }

    /// Routes a [`UiEvent`] through active overlays, contextual [`Keymap`], or widget tree.
    pub fn dispatch_event(&mut self, event: &UiEvent) {
        let has_overlay = !self.runtime.overlays.is_empty();

        // When an overlay (CommandPalette or DeleteConfirmModal) is active, route directly
        // through Runtime::handle_event so focus trapping and Escape dismissal work properly.
        if has_overlay {
            let _ = self.runtime.handle_event(self.root, event);
            self.runtime.flush();
            return;
        }

        if let UiEvent::Key(key_ev) = event {
            let active_route = self.current_route();
            let editing = nyrui::core::events::is_editing_text(
                &self.runtime.arena,
                self.runtime.active_focus(),
            );
            let resolve_ctx = KeyResolveContext {
                active_view: Some(active_route.view_scope()),
                has_overlay: false,
                has_component: false,
                is_editing_text: editing,
            };

            if let Some(shortcut) = self
                .keymap
                .resolve(KeyChord::from_key_event(key_ev), resolve_ctx)
                .copied()
            {
                let msg = match shortcut {
                    NyshShortcut::OpenPalette => NyshMsg::OpenPalette,
                    NyshShortcut::CreateNew => NyshMsg::OpenCreateView,
                    NyshShortcut::DeleteSelected => NyshMsg::OpenDeleteModal,
                    NyshShortcut::ActivateSelected => NyshMsg::ActivateSelected,
                    NyshShortcut::ToggleTheme => NyshMsg::ToggleTheme,
                    NyshShortcut::SubmitForm => NyshMsg::SubmitCreate,
                    NyshShortcut::BackToList => NyshMsg::BackToList,
                    NyshShortcut::Quit => NyshMsg::Quit,
                };
                self.send_msg(msg);
                return;
            }
        }

        let _ = self.runtime.handle_event(self.root, event);
        self.runtime.flush();
    }

    /// Computes layout and renders the full tree + overlays into an offscreen Ratatui [`Buffer`].
    pub fn render_buffer(&mut self, width: u16, height: u16) -> Result<Buffer, io::Error> {
        let area = Rect::new(0, 0, width, height);
        self.runtime.flush();
        self.runtime.layout(self.root, area);
        self.runtime.flush();
        self.renderer
            .render_to_buffer(&mut self.runtime, self.root, width, height)
    }

    /// Renders into an offscreen [`Buffer`] and returns the formatted string snapshot.
    pub fn render_snapshot(&mut self, width: u16, height: u16) -> Result<String, io::Error> {
        let buf = self.render_buffer(width, height)?;
        Ok(nyrui::core::renderer::buffer_to_string(&buf))
    }
}

/// Interactive terminal entrypoint wired into [`Application::tui_runner`].
pub async fn run_interactive_tui(launch: TuiLaunchContext) -> Result<ExitCode, AppError> {
    let guard = TerminalGuard::enter()
        .map_err(|err| AppError::external(format!("failed to enter raw terminal mode: {err}")))?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)
        .map_err(|err| AppError::external(format!("failed to initialize terminal: {err}")))?;

    let mut driver = NyshTuiDriver::new(launch.into_context(), ThemeMode::Dark);
    driver.settle_async().await;

    while !driver.should_quit() {
        driver.drain_async();
        let size = terminal
            .size()
            .map_err(|err| AppError::external(format!("terminal size error: {err}")))?;
        let area = Rect::new(0, 0, size.width, size.height);
        driver.runtime.layout(driver.root, area);
        driver.runtime.flush();

        let renderer = RatatuiRenderer::new();
        terminal
            .draw(|frame| {
                let _ = renderer.draw_runtime(frame, &driver.runtime, driver.root);
            })
            .map_err(|err| AppError::external(format!("terminal draw error: {err}")))?;

        if event::poll(Duration::from_millis(50))
            .map_err(|err| AppError::external(format!("event poll error: {err}")))?
        {
            let raw = event::read()
                .map_err(|err| AppError::external(format!("event read error: {err}")))?;
            if let Some(ui_event) = UiEvent::from_crossterm(raw) {
                driver.dispatch_event(&ui_event);
            }
        }
    }

    guard
        .restore()
        .map_err(|err| AppError::external(format!("failed to restore terminal: {err}")))?;
    Ok(ExitCode::SUCCESS)
}
