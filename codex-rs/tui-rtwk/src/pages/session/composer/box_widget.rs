//! `ComposerBox` — node 3 of the Session Page widget tree (`docs/rtwk-port/session-page-tree.md`
//! §1b): `Column(min)[MentionOptions, SlashOptions, VoiceStrip, Sparkle(BoxWidget → Composer)]`.
//!
//! Note on `EffortScope`: `footer::Effort::over` stays above `BottomPane` (`session/overlay.rs`)
//! because `Footer`'s `StatusLine` (sibling below `ComposerBox`) reads the same `Play`
//! `AnimationController` provider as `Composer`'s `Aura` and `Prompt`.

use std::rc::Rc;

use rtwk::focus::FocusNode;
use rtwk::foundation::{Listenable, ListenableBuilder};
use rtwk::layout::{
    BoxWidget, Column, CrossAxisAlignment, EdgeInsets, FlexFit, Flexible, MainAxisSize,
};
use rtwk::{AnyWidget, Cx, Key, StatelessWidget, impl_widget};

use codex_tui_core::commands::{CommandFlags, ServiceTierCommand};

use crate::app::theme::Tokens;
use crate::pages::session::footer::Sparkle;
use crate::pages::session::popovers::mention;
use crate::sheets::pets::ambient;
use crate::sheets::voice::strip::Strip as VoiceStrip;
use crate::widgets::thread_ui::ThreadUi;

use super::slash_options;

/// The composer box in the session page's bottom pane: the in-layout options views (`MentionOptions`
/// and `SlashOptions`, mutually exclusive), `VoiceStrip`, and `Sparkle(BoxWidget → Composer)`.
#[derive(Clone)]
pub struct ComposerBox {
    pub ui: Rc<ThreadUi>,
    pub focus: FocusNode,
    pub flags: CommandFlags,
    pub tiers: Vec<ServiceTierCommand>,
    pub shell: bool,
    pub eligible: bool,
    pub hidden: bool,
    pub placeholder: &'static str,
    pub passive: bool,
    pub composer: AnyWidget,
}

impl PartialEq for ComposerBox {
    fn eq(&self, other: &ComposerBox) -> bool {
        Rc::ptr_eq(&self.ui, &other.ui)
            && self.focus == other.focus
            && self.flags == other.flags
            && self.tiers == other.tiers
            && self.shell == other.shell
            && self.eligible == other.eligible
            && self.hidden == other.hidden
            && self.placeholder == other.placeholder
            && self.passive == other.passive
            && self.composer == other.composer
    }
}

impl_widget!(stateless eq ComposerBox);

impl ComposerBox {
    /// Mounts this box as a column child whose flex switches between `0` (inflexible) when no
    /// popup is open and `1000` (`FlexFit::Loose`) when mentions or slash options are open — so
    /// the widget tree keeps the same `Flexible` element across popup open/close (never remounting
    /// `ComposerState`) while guaranteeing the footer never overflows on short terminals.
    pub fn slot(self) -> AnyWidget {
        let ui = self.ui.clone();
        let passive = self.passive;
        let listenable = <dyn Listenable>::merge([
            Some(ui.draft.mentions().listenable() as Rc<dyn Listenable>),
            Some(ui.draft.slash().listenable() as Rc<dyn Listenable>),
            Some(ui.find.listenable() as Rc<dyn Listenable>),
        ]);
        AnyWidget::from(ListenableBuilder::new(Rc::new(listenable), move |_, _| {
            let popup_open = !passive
                && !ui.find.active()
                && (ui.draft.mentions().is_open() || ui.draft.slash().is_open());
            Flexible {
                flex: if popup_open { 1000 } else { 0 },
                fit: FlexFit::Loose,
                child: self.clone().into(),
            }
            .into()
        }))
        .with_key(Key::value("composer-box"))
    }
}

impl StatelessWidget for ComposerBox {
    fn build(&self, cx: &mut Cx<'_>) -> AnyWidget {
        let tokens = Tokens::of(cx);
        let prompt_box = BoxWidget::new()
            .style(tokens.prompt_surface(cx, false))
            .padding(EdgeInsets::only(0, 1, 1, 1))
            .child(ambient::reserve(self.composer.clone()));
        let sparkle = AnyWidget::from(Sparkle {
            ui: self.ui.clone(),
            focus: self.focus.clone(),
            flags: self.flags,
            tiers: self.tiers.clone(),
            shell: self.shell,
            eligible: self.eligible,
            hidden: self.hidden,
            placeholder: self.placeholder,
            child: prompt_box.into(),
        })
        .with_key(Key::value("composer"));
        Column::new()
            .main_axis_size(MainAxisSize::Min)
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .overflow_intended(true)
            .child(mention::slot(self.ui.clone()))
            .child(slash_options::slot(self.ui.clone(), self.passive))
            .child(VoiceStrip)
            .child(sparkle)
            .into()
    }
}
