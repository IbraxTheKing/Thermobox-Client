//! Les DTO de l'API v2 de ThermoBox (comme `models/models.ts`). Les dates
//! arrivent en ISO 8601 (ou en tableau pour les anciens serveurs) : gardées
//! en `Value`, lues par `format::parse`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub type DateJson = Option<Value>;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default, Hash)]
#[serde(rename_all = "UPPERCASE")]
pub enum UserRole {
    Admin,
    Manager,
    #[default]
    Viewer,
}

impl UserRole {
    pub const ALL: [UserRole; 3] = [UserRole::Admin, UserRole::Manager, UserRole::Viewer];
    pub fn label(self) -> String {
        crate::i18n::tr(match self {
            UserRole::Admin => "Administrateur",
            UserRole::Manager => "Gestionnaire",
            UserRole::Viewer => "Lecteur",
        })
    }
    pub fn key(self) -> &'static str {
        match self {
            UserRole::Admin => "ADMIN",
            UserRole::Manager => "MANAGER",
            UserRole::Viewer => "VIEWER",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct User {
    #[serde(default)]
    pub id: Option<i64>,
    #[serde(default)]
    pub username: String,
    #[serde(default, rename = "type")]
    pub role: Option<UserRole>,
    #[serde(default)]
    pub first_name: Option<String>,
    #[serde(default)]
    pub last_name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub must_change_password: Option<bool>,
    #[serde(default)]
    pub provisional_expires_at: Option<String>,
}

#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UserChanges {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "type")]
    pub role: Option<UserRole>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvisionalPassword {
    pub id: Option<i64>,
    pub username: String,
    pub password: String,
    pub expires_at: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PasswordPolicy {
    pub min_length: usize,
    #[serde(default)]
    pub max_bytes: usize,
    #[serde(default)]
    pub letter: bool,
    #[serde(default)]
    pub digit: bool,
    #[serde(default)]
    pub not_username: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginResponse {
    pub token: String,
    #[serde(default)]
    pub expires_at: Option<String>,
    pub user: User,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Hash, PartialOrd, Ord)]
#[serde(rename_all = "UPPERCASE")]
pub enum RoomKind {
    Building,
    Floor,
    Room,
    Device,
}

impl RoomKind {
    pub const ORDER: [RoomKind; 4] = [RoomKind::Building, RoomKind::Floor, RoomKind::Room, RoomKind::Device];
    pub fn label(self) -> String {
        crate::i18n::tr(match self {
            RoomKind::Building => "Bâtiment",
            RoomKind::Floor => "Étage",
            RoomKind::Room => "Salle",
            RoomKind::Device => "Boîtier",
        })
    }
    pub fn with_article(self) -> String {
        crate::i18n::tr(match self {
            RoomKind::Building => "un bâtiment",
            RoomKind::Floor => "un étage",
            RoomKind::Room => "une salle",
            RoomKind::Device => "un boîtier",
        })
    }
    pub fn icon(self) -> nativeui::StandardIcon {
        use nativeui::StandardIcon as I;
        match self {
            RoomKind::Building => I::Building,
            RoomKind::Floor => I::Layers,
            RoomKind::Room => I::Home,
            RoomKind::Device => I::Wifi,
        }
    }
    /// Parents possibles.
    pub fn parents(self) -> &'static [RoomKind] {
        match self {
            RoomKind::Building => &[],
            RoomKind::Floor => &[RoomKind::Building],
            RoomKind::Room => &[RoomKind::Floor, RoomKind::Building],
            RoomKind::Device => &[RoomKind::Room],
        }
    }
    pub fn children(self) -> &'static [RoomKind] {
        match self {
            RoomKind::Building => &[RoomKind::Floor, RoomKind::Room],
            RoomKind::Floor => &[RoomKind::Room],
            RoomKind::Room => &[RoomKind::Device],
            RoomKind::Device => &[],
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Element {
    pub id: i64,
    pub name: Option<String>,
    pub kind: RoomKind,
    #[serde(default)]
    pub accessible: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveSetpoint {
    pub value: Option<f64>,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub inherited: bool,
    #[serde(default)]
    pub source_id: Option<i64>,
    #[serde(default)]
    pub source_name: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: i64,
    pub name: Option<String>,
    pub kind: RoomKind,
    pub parent_id: Option<i64>,
    #[serde(default)]
    pub attached: bool,
    #[serde(default)]
    pub accessible: bool,
    pub temperature: Option<f64>,
    #[serde(default)]
    pub last_measurement: Option<String>,
    #[serde(default)]
    pub devices: i64,
    #[serde(default)]
    pub setpoint: Option<EffectiveSetpoint>,
    #[serde(default)]
    pub image: Option<i64>,
    #[serde(default)]
    pub favorite: bool,
}

impl Node {
    pub fn name(&self) -> String {
        self.name.clone().unwrap_or_default()
    }
    pub fn setpoint_value(&self) -> Option<f64> {
        self.setpoint.as_ref().and_then(|s| s.value)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Tree {
    #[serde(default)]
    pub all: bool,
    #[serde(default)]
    pub devices_visible: bool,
    #[serde(default)]
    pub nodes: Vec<Node>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceMeasurement {
    pub id: i64,
    pub name: Option<String>,
    pub value: Option<f64>,
    pub date: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DetailElement {
    pub element: Node,
    #[serde(default)]
    pub ancestors: Vec<Element>,
    #[serde(default)]
    pub children: Vec<Element>,
    #[serde(default)]
    pub measurements: Vec<DeviceMeasurement>,
    #[serde(default)]
    pub own_setpoints: Vec<EffectiveSetpoint>,
    #[serde(default)]
    pub rooms: Vec<Node>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementRequest {
    pub kind: RoomKind,
    pub name: String,
    pub parent_id: Option<i64>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Point {
    pub date: Option<String>,
    pub value: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Series {
    pub id: i64,
    pub name: Option<String>,
    #[serde(default)]
    pub points: Vec<Point>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Default)]
pub struct History {
    #[serde(default)]
    pub devices: Vec<Series>,
    #[serde(default)]
    pub rooms: Vec<Series>,
    #[serde(default)]
    pub average: Vec<Point>,
    #[serde(default)]
    pub setpoints: Vec<Point>,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SetpointSending {
    #[serde(default)]
    pub kept: Vec<EffectiveSetpoint>,
    #[serde(default)]
    pub replaced: Vec<Element>,
    #[serde(default)]
    pub devices: Vec<Element>,
    #[serde(default)]
    pub failures: Vec<Element>,
}

#[derive(Clone, Debug, Deserialize, Serialize, Default)]
pub struct Temperature {
    #[serde(default)]
    pub id: Option<i64>,
    pub value: Option<f64>,
    #[serde(default)]
    pub date: DateJson,
}

#[derive(Clone, Debug, Deserialize, Default, PartialEq)]
pub struct Access {
    #[serde(default)]
    pub restricted: bool,
    #[serde(default)]
    pub elements: Vec<Element>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Member {
    pub id: i64,
    pub username: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Group {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    #[serde(default)]
    pub members: Vec<Member>,
    #[serde(default)]
    pub elements: Vec<Element>,
}

#[derive(Clone, Debug, Serialize)]
pub struct GroupRequest {
    pub name: String,
    pub description: Option<String>,
    pub members: Vec<i64>,
    pub elements: Vec<i64>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Settings {
    pub style: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
pub struct TemperatureRange {
    pub min: f64,
    pub max: f64,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
pub struct TemperatureLimits {
    pub measurement: TemperatureRange,
    pub setpoint: TemperatureRange,
}

#[derive(Clone, Debug, Deserialize, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub api_versions: Vec<String>,
    #[serde(default)]
    pub logo: Option<String>,
    #[serde(default)]
    pub logo_source: Option<String>,
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    /// Port où il répond aussi en HTTPS (27.1).
    #[serde(default)]
    pub https_port: Option<u16>,
    /// Qui peut créer un compte (27.1.1) : public, invitation, admin ou disabled.
    #[serde(default)]
    pub registration: Option<String>,
}

/// Une invitation à créer un compte (`GET /invitations`), sans son code.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invitation {
    pub id: String,
    pub note: Option<String>,
    pub expires_at: String,
}

/// Celle qui vient d'être créée : la seule réponse qui donne le code.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewInvitation {
    pub code: String,
    pub expires_at: String,
}

/// HTTPS du serveur (`GET /server/https`, 27.1).
#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct HttpsStatus {
    pub enabled: bool,
    pub running: bool,
    /// Décidé sur la machine du serveur (THERMOBOX_HTTPS).
    pub locked: bool,
    pub port: u16,
    pub error: Option<String>,
    pub self_signed: Option<bool>,
    pub fingerprint: Option<String>,
    pub valid_until: Option<String>,
    /// HTTP répond aussi ; absent avant la 27.1.1, où c'était toujours le cas.
    pub http_enabled: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ServerMetrics {
    pub process_cpu: Option<f64>,
    pub system_cpu: Option<f64>,
    #[serde(default)]
    pub processors: i64,
    #[serde(default)]
    pub heap_used_mb: f64,
    #[serde(default)]
    pub heap_committed_mb: f64,
    #[serde(default)]
    pub heap_max_mb: f64,
    #[serde(default)]
    pub non_heap_used_mb: f64,
    #[serde(default)]
    pub threads: i64,
    #[serde(default)]
    pub gc_count: i64,
    #[serde(default)]
    pub gc_time_ms: f64,
    #[serde(default)]
    pub uptime_seconds: i64,
}

// ── Mises à jour du serveur ─────────────────────────────────────────────

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AvailableVersion {
    pub version: String,
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub type_label: String,
    #[serde(default)]
    pub recommended: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub older: bool,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub migration: Option<String>,
    #[serde(default)]
    pub incompatible: bool,
    #[serde(default)]
    pub blocked_by: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct InstallationStep {
    pub title: String,
    pub state: String,
    #[serde(default)]
    pub detail: String,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Installation {
    pub id: String,
    pub target: String,
    pub from: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub started_at: String,
    pub state: String,
    #[serde(default)]
    pub message: String,
    pub backup_file: Option<String>,
    pub finished_at: Option<String>,
    #[serde(default)]
    pub steps: Vec<InstallationStep>,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpdatesState {
    pub component: Option<String>,
    pub installed_version: Option<String>,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub daily_check: bool,
    pub last_check: Option<String>,
    pub error: Option<String>,
    #[serde(default)]
    pub update_available: bool,
    pub latest_patch: Option<AvailableVersion>,
    pub latest_feature: Option<AvailableVersion>,
    #[serde(default)]
    pub available: Vec<AvailableVersion>,
    #[serde(default)]
    pub older_versions: Vec<AvailableVersion>,
    pub automatic_install: Option<bool>,
    pub install_mode: Option<String>,
    pub installation: Option<Installation>,
    pub installed_rollback: Option<bool>,
    pub installed_notes: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct UpdateCheck {
    pub level: String,
    pub title: String,
    #[serde(default)]
    pub detail: String,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Preparation {
    pub version: AvailableVersion,
    pub installed_version: Option<String>,
    #[serde(default)]
    pub installable: bool,
    #[serde(default)]
    pub checks: Vec<UpdateCheck>,
    #[serde(default)]
    pub backup_required: bool,
    #[serde(default)]
    pub simple_rollback: bool,
    #[serde(default)]
    pub confirmation_required: bool,
}

// ── Import d'utilisateurs ───────────────────────────────────────────────

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportSession {
    pub id: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub columns: Vec<String>,
    #[serde(default)]
    pub sample: Vec<Vec<String>>,
    #[serde(default)]
    pub row_count: usize,
    #[serde(default)]
    pub suggested: HashMap<String, String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportOptions {
    pub mapping: HashMap<String, String>,
    pub default_role: UserRole,
    pub validity_days: u32,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportRow {
    pub line: i64,
    pub username: Option<String>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub email: Option<String>,
    #[serde(default)]
    pub role: UserRole,
    pub status: String,
    #[serde(default)]
    pub problems: Vec<String>,
    #[serde(default)]
    pub username_made: bool,
    #[serde(default)]
    pub username_adjusted: bool,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct ImportCheck {
    #[serde(default)]
    pub rows: Vec<ImportRow>,
    #[serde(default)]
    pub create: usize,
    #[serde(default)]
    pub duplicates: usize,
    #[serde(default)]
    pub invalid: usize,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CreatedAccount {
    pub line: i64,
    pub id: Option<i64>,
    pub username: String,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub email: Option<String>,
    #[serde(default)]
    pub role: UserRole,
    pub password: String,
    pub expires_at: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct ImportFailure {
    pub line: i64,
    pub problem: String,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct ImportResult {
    #[serde(default)]
    pub created: Vec<CreatedAccount>,
    #[serde(default)]
    pub skipped: Vec<ImportRow>,
    #[serde(default)]
    pub failed: Vec<ImportFailure>,
}

// ── Alertes ─────────────────────────────────────────────────────────────

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AlertMonitorStatus {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub last_run: DateJson,
    #[serde(default)]
    pub watched_rooms: i64,
    pub last_error: Option<String>,
    #[serde(default)]
    pub run_by_another_server: bool,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AlertEmailSettings {
    pub host: String,
    pub port: u16,
    pub security: String,
    pub username: Option<String>,
    #[serde(default)]
    pub password_set: bool,
    pub from: String,
    pub from_name: Option<String>,
    #[serde(default)]
    pub recipients: Vec<String>,
    pub template: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AlertWebhookSettings {
    pub format: String,
    pub url_preview: Option<String>,
    #[serde(default)]
    pub url_set: bool,
    #[serde(default)]
    pub authorization_set: bool,
    #[serde(default)]
    pub signing_secret_set: bool,
    pub template: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AlertChannel {
    pub id: i64,
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub enabled: bool,
    pub email: Option<AlertEmailSettings>,
    pub webhook: Option<AlertWebhookSettings>,
    #[serde(default)]
    pub secret_unreadable: bool,
}

#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AlertEmailRequest {
    pub host: String,
    pub port: u16,
    pub security: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    pub from: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_name: Option<String>,
    pub recipients: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
}

#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AlertWebhookRequest {
    pub format: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorization: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signing_secret: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
}

#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AlertChannelRequest {
    pub name: String,
    pub kind: String,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<AlertEmailRequest>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub webhook: Option<AlertWebhookRequest>,
}

#[derive(Clone, Debug, Deserialize, Default, PartialEq)]
pub struct AlertElement {
    pub id: i64,
    pub name: Option<String>,
    pub kind: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AlertRule {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub enabled: bool,
    pub tolerance: f64,
    pub min_duration_seconds: i64,
    pub clear_after_seconds: i64,
    pub reminder_seconds: i64,
    #[serde(default)]
    pub notify_resolution: bool,
    #[serde(default)]
    pub global: bool,
    #[serde(default)]
    pub scope: Vec<AlertElement>,
    #[serde(default)]
    pub channels: Vec<AlertElement>,
}

#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AlertRuleRequest {
    pub name: String,
    pub enabled: bool,
    pub tolerance: f64,
    pub min_duration_seconds: i64,
    pub clear_after_seconds: i64,
    pub reminder_seconds: i64,
    pub notify_resolution: bool,
    pub global: bool,
    pub scope: Vec<i64>,
    pub channels: Vec<i64>,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AlertDevice {
    pub id: i64,
    pub name: Option<String>,
    pub temperature: Option<f64>,
    #[serde(default)]
    pub at: DateJson,
    #[serde(default)]
    pub exceeding: bool,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AlertDelivery {
    pub id: i64,
    pub event_id: Option<i64>,
    pub channel_id: Option<i64>,
    #[serde(default)]
    pub channel_name: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub attempts: i64,
    #[serde(default)]
    pub next_attempt_at: DateJson,
    pub last_error: Option<String>,
    #[serde(default)]
    pub created_at: DateJson,
    #[serde(default)]
    pub sent_at: DateJson,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AlertEvent {
    pub id: i64,
    pub rule_id: Option<i64>,
    #[serde(default)]
    pub rule_name: String,
    pub room_id: i64,
    pub room_name: Option<String>,
    #[serde(default)]
    pub place: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub exceeded_since: DateJson,
    #[serde(default)]
    pub triggered_at: DateJson,
    #[serde(default)]
    pub resolved_at: DateJson,
    #[serde(default)]
    pub setpoint: f64,
    #[serde(default)]
    pub threshold: f64,
    pub current_setpoint: Option<f64>,
    #[serde(default)]
    pub temperature: f64,
    #[serde(default)]
    pub peak: f64,
    pub last_temperature: Option<f64>,
    #[serde(default)]
    pub devices: Vec<AlertDevice>,
    #[serde(default)]
    pub reminders: i64,
    pub reason: Option<String>,
    #[serde(default)]
    pub delivery_failed: bool,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AlertRuleRoom {
    pub id: i64,
    pub name: Option<String>,
    #[serde(default)]
    pub place: String,
    pub setpoint: Option<f64>,
    pub threshold: Option<f64>,
    pub temperature: Option<f64>,
    #[serde(default)]
    pub measured_at: DateJson,
    #[serde(default)]
    pub exceeding: bool,
    pub alert_id: Option<i64>,
    #[serde(default)]
    pub alert_since: DateJson,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AlertOverview {
    #[serde(default)]
    pub status: AlertMonitorStatus,
    #[serde(default)]
    pub channels: Vec<AlertChannel>,
    #[serde(default)]
    pub rules: Vec<AlertRule>,
    #[serde(default)]
    pub active: Vec<AlertEvent>,
    #[serde(default)]
    pub failed_deliveries: Vec<AlertDelivery>,
}

// ── Journal d'audit ─────────────────────────────────────────────────────

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    pub id: i64,
    #[serde(default)]
    pub at: DateJson,
    pub user_id: Option<i64>,
    #[serde(default)]
    pub username: String,
    pub role: Option<UserRole>,
    #[serde(default)]
    pub action: String,
    pub target_type: Option<String>,
    pub target_id: Option<i64>,
    pub target_name: Option<String>,
    #[serde(default)]
    pub details: Option<Value>,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct AuditPage {
    #[serde(default)]
    pub total: i64,
    #[serde(default)]
    pub entries: Vec<AuditEntry>,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct AuditUser {
    pub id: Option<i64>,
    pub username: String,
}

// ── Notifications de consigne ───────────────────────────────────────────

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetpointEvent {
    pub room_id: i64,
    pub name: String,
    #[serde(default)]
    pub place: String,
    pub state: String,
    #[serde(default)]
    pub previous: String,
    pub temperature: f64,
    pub setpoint: f64,
    #[serde(default)]
    pub at: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct SetpointEvents {
    #[serde(default)]
    pub since: String,
    pub now: String,
    #[serde(default)]
    pub events: Vec<SetpointEvent>,
}
