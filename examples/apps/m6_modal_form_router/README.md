# Milestone 6 Verification: Theme, Overlays, Typed Router & `FormState`

This example app validates all Phase 5 core subsystems in `nyrui-core` (**RFC-0001 §9.2, §11.1, §11.3, §11.4** and **RFC-0002 §4.4**):

1. **Semantic `Theme`:** Reactive `Signal<Theme>` dark/light switching (`Theme::dark()` / `Theme::light()`).
2. **Typed `Router<AppRoute>`:**
   - `AppRoute::IdentityList` (`keep_alive = true`) retains local state and restores focus when returning via `back()`.
   - `AppRoute::CreateIdentity` is protected by a `BeforeLeave` guard that cancels navigation whenever `FormState<CreateIdentityInput>::is_dirty()` is `true`.
   - `AppRoute::Settings` demonstrates standard unmount-on-leave navigation.
3. **Typed `FormState<CreateIdentityInput>` & `Action` `ValidationErrors`:**
   - Tracks `dirty`, `touched`, `OnBlur` / `OnSubmit` validation, and dependent field invalidation (`passphrase` -> `confirm_passphrase`).
   - Maps `AppError::Validation(ValidationErrors)` returned by `ActionDispatcher::dispatch` directly into inline field diagnostics.
4. **`OverlayManager` Modal Z-Stacking & Focus Trapping:**
   - Attempting to leave a dirty form opens a focus-trapping `ConfirmDiscardModal` rendered over the form with `ratatui::widgets::Clear`.
   - `Tab` / `Shift+Tab` stay trapped inside the modal, backdrop clicks are blocked on underlying views, and `Esc` dismisses the modal while restoring focus to the exact previously focused form field.

## Running

Headless `TestBackend` verification:

```bash
cargo run -p m6_modal_form_router
```

Interactive terminal UI (`CrosstermBackend` + `TerminalGuard`):

```bash
cargo run -p m6_modal_form_router -- --interactive
```

### Interactive Controls

- `n` — Navigate to `CreateIdentity` form
- `s` — Navigate to `Settings` (or submit form when on `CreateIdentity`)
- `b` — Navigate `back()` (triggers `BeforeLeave` guard + discard modal if form is dirty)
- `e` — Edit form fields / toggle valid vs. invalid values on `CreateIdentity`
- `d` — Confirm discard inside the modal (resets form and completes `back()`)
- `t` — Toggle Dark / Light semantic `Theme`
- `Tab` / `Shift+Tab` — Traverse focus (trapped inside modal when open)
- `Esc` — Close modal (restoring focus) or quit when no modal is open
- `q` / `Ctrl+Q` — Quit
