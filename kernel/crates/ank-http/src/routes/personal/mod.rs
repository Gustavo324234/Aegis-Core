use crate::state::AppState;
use axum::{
    routing::{delete, get, post, put},
    Router,
};

mod daily_hub;
mod devices;
mod mobile_ingest;
mod panels;
mod people;
mod proactive;
mod proactive_exec;
mod proactive_standing_orders;
mod proactive_undo;
mod summary_facts;
mod sync_delta;

#[cfg(test)]
mod tests;

pub use mobile_ingest::MobileNotificationRequest;
pub use panels::{ChecklistToggleRequest, PanelUpsertRequest};
pub use people::{PersonDeleteQuery, PersonWriteRequest};
pub use proactive::{ApproveRequest, ProactiveSettingsRequest, SnoozeRequest};
pub(crate) use proactive_exec::execute_claimed_proposal;
pub use summary_facts::{get_chronos_events, ChronosEventsQuery, UpdateFactRequest};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/summary", get(summary_facts::get_personal_summary))
        .route("/daily-hub", get(daily_hub::get_daily_hub))
        .route("/facts", get(summary_facts::list_facts))
        .route(
            "/facts/:id",
            delete(summary_facts::delete_fact).put(summary_facts::update_fact),
        )
        .route("/expenses/:id", delete(summary_facts::delete_expense))
        .route("/reminders/:id", delete(summary_facts::delete_reminder))
        .route(
            "/reminders/:id/complete",
            post(summary_facts::complete_reminder),
        )
        .route(
            "/chronos/consolidate",
            post(summary_facts::consolidate_chronos),
        )
        .route(
            "/proactive/settings",
            get(proactive::get_proactive_settings).put(proactive::update_proactive_settings),
        )
        .route("/proactive/cards", get(proactive::get_proactive_cards))
        .route(
            "/proactive/:id/approve",
            post(proactive::approve_proactive_card),
        )
        .route(
            "/proactive/:id/snooze",
            post(proactive::snooze_proactive_card),
        )
        .route(
            "/proactive/:id/dismiss",
            post(proactive::dismiss_proactive_card),
        )
        .route(
            "/proactive/undo/:undo_id",
            post(proactive_undo::undo_proactive_action),
        )
        .route(
            "/proactive/standing-orders",
            get(proactive_standing_orders::list_standing_orders)
                .post(proactive_standing_orders::create_standing_order),
        )
        .route(
            "/proactive/standing-orders/:id",
            put(proactive_standing_orders::set_standing_order_enabled)
                .delete(proactive_standing_orders::delete_standing_order),
        )
        .route(
            "/proactive/radar",
            get(proactive_standing_orders::get_anticipatory_radar),
        )
        .route("/proactive/scan", post(proactive::scan_proactive_radar))
        .route(
            "/proactive/anticipatory-settings",
            get(proactive_standing_orders::get_anticipatory_settings)
                .put(proactive_standing_orders::update_anticipatory_settings),
        )
        .route(
            "/mobile-notifications",
            post(mobile_ingest::ingest_mobile_notification),
        )
        .route("/devices/push-token", post(devices::register_push_token))
        .route(
            "/devices/push-token/:device_id",
            delete(devices::revoke_push_token),
        )
        .route("/sync/delta", get(sync_delta::get_sync_delta))
        .route(
            "/panels",
            get(panels::list_panels).post(panels::create_panel),
        )
        .route(
            "/panels/:id",
            put(panels::update_panel).delete(panels::delete_panel),
        )
        .route(
            "/panels/:id/checklist",
            post(panels::toggle_panel_checklist),
        )
}

/// CORE-420: router del Directorio de Personas Unificado (`/api/people`).
pub fn people_router() -> Router<AppState> {
    Router::new()
        .route(
            "/",
            get(people::list_people)
                .post(people::create_person)
                .put(people::update_person)
                .delete(people::delete_person_route),
        )
        .route(
            "/:id",
            get(people::get_person_by_id)
                .put(people::update_person_by_id_route)
                .delete(people::delete_person_by_id_route),
        )
}
