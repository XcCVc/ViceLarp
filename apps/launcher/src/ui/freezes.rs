//! The Runs page's "Freezes" section (`crate::freezes`).

use eframe::egui::{self, RichText};

use super::theme::*;
use super::widgets::{Icon, card, icon_line};

/// The last run's freezes; nothing where there is nothing to say.
pub(super) fn freezes_card(ui: &mut egui::Ui, logs: &std::path::Path) {
    let Some(summary) = crate::freezes::cached(logs) else {
        return;
    };
    card(ui, Icon::Clock, "Freezes", |ui| {
        ui.label(RichText::new(&summary.headline).font(semibold(13.5)).color(TEXT));
        if let Some(note) = &summary.note {
            icon_line(ui, Icon::Warn, note, SOFT);
        }
        for slow in &summary.slows {
            icon_line(ui, Icon::Warn, slow, SOFT);
        }
        for cause in &summary.causes {
            icon_line(ui, Icon::Info, cause, SOFT);
        }
        ui.label(RichText::new("Each one is in logs\\freezes.txt. Send it with the logs if you report this.").size(12.5).color(WEAK));
    });
}
