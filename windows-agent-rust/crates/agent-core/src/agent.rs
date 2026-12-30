//! Public API for the GUI crate: [`AgentHandle`] with start/stop,
//! status events, pairing code, config access, provider planning hook,
//! live-voice hook, and command execution entry points.

use crate::action_log::ActionLog;
use crate::config::{self, AgentConfig, SecretStore};
use crate::dispatcher::{ConfirmHub, Dispatcher, ProviderPlanner};
use crate::masking::MaskToggle;
use crate::platform::{default_platform, Platform};
use crate::protocol::*;
use crate::relay::{start_relay, RelayHandle, RelayState};
use crate::routines::RoutineStore;
use crate::server::{start_server, ServerConfig, ServerHandle};
use crate::voice::LiveVoiceHandler;
use serde_json::{Map, Value};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

#[derive(Debug, Clone, PartialEq)]
pub enum AgentStatus {
    Stopped,
    Running {
        addr: SocketAddr,
        relay: RelayState,
        /// Why the relay is down, in plain words (empty = no problem).
        relay_problem: String,
        pc_state: PcState,
        phone_sessions: usize,
    },
    Error(String),
}


/// Read the GUI Permissions toggles saved in config (`guiPermissions`)
/// so the dispatcher enforces them from the first command, before the
/// GUI ever opens the Permissions screen.
fn sync_permissions_from_config(dispatcher: &Dispatcher, cfg: &AgentConfig) {
    let mut map = std::collections::HashMap::new();
    if let Some(obj) = cfg.extra.get("guiPermissions").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if let Some(b) = v.as_bool() {
                map.insert(k.clone(), b);
            }
        }
    }
    dispatcher.sync_gui_permissions(&map);
}

/// Config key: the paired phone encrypts, so plain links are refused.
const SECURE_ONLY_KEY: &str = "secureOnly";
const PHONES_KEY: &str = "phones";

fn secure_only(cfg: &AgentConfig) -> bool {
    cfg.extra.get(SECURE_ONLY_KEY).and_then(|v| v.as_bool()).unwrap_or(false)
}

pub struct AgentHandle {
    config: Mutex<AgentConfig>,
    config_path: PathBuf,
    dispatcher: Arc<Dispatcher>,
    hub: Arc<ConfirmHub>,
    server: Mutex<Option<ServerHandle>>,
    relay: Mutex<Option<RelayHandle>>,
    watching_clipboard: std::sync::atomic::AtomicBool,
    scheduler: Mutex<Option<tokio::task::JoinHandle<()>>>,
    status_tx: watch::Sender<AgentStatus>,
    pub status: watch::Receiver<AgentStatus>,
    pc_name: String,
    secret_store: SecretStore,
}

impl AgentHandle {
    /// Load config (v1 paths/keys) and wire the dispatcher. Does not
    /// start listening until [`AgentHandle::start`].
    pub fn new() -> Arc<Self> {
        Self::with_paths(config::config_path(), config::history_path())
    }

    pub fn with_paths(config_path: PathBuf, history_path: PathBuf) -> Arc<Self> {
        let cfg = AgentConfig::load(&config_path);
        let hub = ConfirmHub::new();
        let dispatcher = Dispatcher::new(
            default_platform(),
            Arc::new(RoutineStore::new(history_path)),
            Arc::new(ActionLog::new(ActionLog::default_dir())),
            Some(hub.clone()),
            Arc::new(MaskToggle::new(config_path.clone())),
        );
        sync_permissions_from_config(&dispatcher, &cfg);
        dispatcher.sync_settings_from_config(&cfg);
        Self::assemble(cfg, config_path, dispatcher, hub)
    }

    fn assemble(
        cfg: AgentConfig,
        config_path: PathBuf,
        dispatcher: Arc<Dispatcher>,
        hub: Arc<ConfirmHub>,
    ) -> Arc<Self> {
        dispatcher.set_secure_only(secure_only(&cfg));
        let (status_tx, status_rx) = watch::channel(AgentStatus::Stopped);
        let handle = Arc::new(Self {
            config: Mutex::new(cfg),
            config_path,
            dispatcher,
            hub,
            server: Mutex::new(None),
            relay: Mutex::new(None),
            watching_clipboard: Default::default(),
            scheduler: Mutex::new(None),
            status_tx,
            status: status_rx,
            pc_name: machine_name(),
            secret_store: SecretStore::gemini(),
        });
        let weak = Arc::downgrade(&handle);
        handle.dispatcher.set_secure_sink(Some(Arc::new(move || {
            if let Some(handle) = weak.upgrade() {
                let _ = handle.update_config(|cfg| {
                    cfg.extra.insert(SECURE_ONLY_KEY.into(), Value::Bool(true));
                });
            }
        })));
        handle.dispatcher.phones().load(handle.config().extra.get(PHONES_KEY));
        let weak = Arc::downgrade(&handle);
        handle.dispatcher.phones().on_change(Arc::new(move || {
            if let Some(handle) = weak.upgrade() {
                let phones = handle.dispatcher.phones().to_json();
                let _ = handle.update_config(|cfg| {
                    cfg.extra.insert(PHONES_KEY.into(), phones);
                });
            }
        }));
        handle
    }

    /// Custom platform (tests / GUI fakes).
    pub fn with_platform(
        config_path: PathBuf,
        history_path: PathBuf,
        platform: Arc<dyn Platform>,
    ) -> Arc<Self> {
        let cfg = AgentConfig::load(&config_path);
        let hub = ConfirmHub::new();
        let dispatcher = Dispatcher::new(
            platform,
            Arc::new(RoutineStore::new(history_path)),
            Arc::new(ActionLog::new(ActionLog::default_dir())),
            Some(hub.clone()),
            Arc::new(MaskToggle::new(config_path.clone())),
        );
        sync_permissions_from_config(&dispatcher, &cfg);
        dispatcher.sync_settings_from_config(&cfg);
        Self::assemble(cfg, config_path, dispatcher, hub)
    }

    pub fn dispatcher(&self) -> &Arc<Dispatcher> {
        &self.dispatcher
    }
    pub fn pc_name(&self) -> &str {
        &self.pc_name
    }

    pub fn config(&self) -> AgentConfig {
        self.config.lock().unwrap().clone()
    }

    pub fn update_config(&self, update: impl FnOnce(&mut AgentConfig)) -> std::io::Result<()> {
        let mut cfg = self.config.lock().unwrap();
        update(&mut cfg);
        cfg.repair();
        // Usage counters live in the dispatcher between saves;
        // every config save carries today's counts with it.
        cfg.usage = self.dispatcher.usage_today();
        let saved = cfg.save(&self.config_path);
        // Permission toggles and enforced settings saved through
        // config apply at once, on every command path, no restart.
        sync_permissions_from_config(&self.dispatcher, &cfg);
        self.dispatcher.sync_settings_from_config(&cfg);
        self.dispatcher.apply_brain_settings_from_config(&cfg);
        saved
    }

    /// Persist today's usage counters (and nothing else changes).
    pub fn persist_usage(&self) -> std::io::Result<()> {
        self.update_config(|_| {})
    }

    /// Set one GUI permission toggle and enforce it immediately.
    pub fn set_gui_permission(&self, id: &str, enabled: bool) {
        self.dispatcher.set_gui_permission(id, enabled);
    }

    pub fn pairing_code(&self) -> String {
        self.config.lock().unwrap().pairing_code.clone()
    }
    pub fn pairing_code_grouped(&self) -> String {
        self.config.lock().unwrap().pairing_code_grouped()
    }

    /// Regenerate the pairing code (GUI confirms first). Caller should
    /// restart the agent so server/relay pick up the new code. Note:
    /// the old relay room is abandoned, not purged (v1 behavior).
    pub fn regenerate_pairing_code(&self) -> std::io::Result<String> {
        let code = config::generate_pairing_code();
        self.update_config(|cfg| {
            cfg.pairing_code = code.clone();
            cfg.extra.remove(SECURE_ONLY_KEY);
        })?;
        self.dispatcher.set_secure_only(false);
        self.dispatcher.phones().forget_all();
        Ok(code)
    }

    /// Shut one phone out. It knows the pairing code, so the code
    /// changes; the phones connected right now come along by
    /// themselves, any other has to scan the QR code again.
    pub async fn remove_phone(&self, id: &str) -> Result<(), String> {
        let code = config::generate_pairing_code();
        self.dispatcher.phones().move_to_new_code(&code, id);
        // Let the message leave before the connections close.
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        self.update_config(|cfg| cfg.pairing_code = code).map_err(|e| e.to_string())?;
        self.dispatcher.log_connection("phone_removed", "A phone was removed; the pairing code is new.");
        if self.is_running() {
            self.restart().await?;
        }
        Ok(())
    }

    /// QR pairing payload JSON (v1 shape). Host may be empty when only
    /// relay is available.
    pub fn pairing_payload(&self) -> PairingPayload {
        let cfg = self.config.lock().unwrap();
        let listening = self.dispatcher.lan_port();
        PairingPayload {
            host: lan_ipv4().unwrap_or_default(),
            port: if listening == 0 { cfg.port } else { listening },
            code: cfg.pairing_code.clone(),
            pc_name: self.pc_name.clone(),
            relay_url: if cfg.relay_enabled() {
                Some(cfg.relay_url.clone())
            } else {
                None
            },
        }
    }

    /// Provider planning hook (Gemini/ChatGPT/Claude/local in GUI crate).
    pub fn set_planner(&self, planner: Option<Arc<dyn ProviderPlanner>>) {
        self.dispatcher.set_planner(planner);
    }
    pub fn planner_name(&self) -> Option<String> {
        self.dispatcher.planner_name()
    }

    /// Live-voice handler hook (Gemini Live in GUI crate).
    pub fn set_live_voice(&self, handler: Option<Arc<dyn LiveVoiceHandler>>) {
        self.dispatcher.set_live_voice(handler);
    }

    /// Gemini key storage (DPAPI on Windows, never logged/shown).
    pub fn secret_store(&self) -> &SecretStore {
        &self.secret_store
    }

    /// Command execution entry for live-voice function calls / GUI test.
    pub async fn execute_function_call(&self, name: &str, args: Value) -> Value {
        self.dispatcher.execute_function_call(name, args).await
    }
    pub async fn execute_text(&self, text: &str, source: &str) -> CommandResult {
        self.dispatcher.execute(CommandRequest::new_text(text), source).await
    }
    pub async fn execute_structured(
        &self,
        command: &str,
        params: Map<String, Value>,
        source: &str,
    ) -> CommandResult {
        self.dispatcher.execute_structured(command, params, source).await
    }

    pub fn is_running(&self) -> bool {
        self.server.lock().unwrap().is_some()
    }

    pub fn current_status(&self) -> AgentStatus {
        // Read the relay in one go: taking its lock twice inside one
        // expression makes the thread wait for itself forever.
        let (relay, relay_problem) = {
            let relay = self.relay.lock().unwrap();
            match relay.as_ref() {
                Some(r) => (*r.state.borrow(), r.problem.borrow().clone()),
                None => (RelayState::Disconnected, Default::default()),
            }
        };
        match self.server.lock().unwrap().as_ref() {
            None => AgentStatus::Stopped,
            Some(server) => AgentStatus::Running {
                addr: server.addr,
                relay,
                relay_problem,
                pc_state: self.dispatcher.platform().pc_state(),
                phone_sessions: self.hub.session_count(),
            },
        }
    }

    fn publish_status(&self) {
        let _ = self.status_tx.send(self.current_status());
    }

    /// Start LAN server (0.0.0.0:port, pairing code required), relay
    /// client when configured, and the routine scheduler.
    pub async fn start(&self) -> Result<SocketAddr, String> {
        if self.is_running() {
            return Ok(self.server.lock().unwrap().as_ref().unwrap().addr);
        }
        // A new code must be on disk before a phone uses it, or the next
        // start makes another one and the phone is locked out.
        if let Err(e) = self.update_config(|_| {}) {
            self.dispatcher.log_connection("config_not_saved", &e.to_string());
        }
        let cfg = self.config();
        self.dispatcher.log_connection("app_start", "SayDesk is starting its connections.");
        let server = self.listen(&cfg).await.map_err(|e| {
            let _ = self.status_tx.send(AgentStatus::Error(e.to_string()));
            self.dispatcher.log_connection("wifi_port_failed", &e.to_string());
            format!("Could not start the server on port {}: {e}", cfg.port)
        })?;
        let addr = server.addr;
        if !self.watching_clipboard.swap(true, std::sync::atomic::Ordering::SeqCst) {
            crate::clipboard::watch(&self.dispatcher);
        }
        self.dispatcher.set_lan_port(addr.port());
        self.dispatcher.log_connection("wifi_ready", &format!("Listening on port {}.", addr.port()));
        *self.server.lock().unwrap() = Some(server);

        self.dispatcher.set_relay_url(cfg.relay_enabled().then(|| cfg.relay_url.clone()));
        if cfg.relay_enabled() {
            let relay = start_relay(
                self.dispatcher.clone(),
                cfg.relay_url.clone(),
                cfg.pairing_code.clone(),
                self.pc_name.clone(),
            );
            *self.relay.lock().unwrap() = Some(relay);
        }
        *self.scheduler.lock().unwrap() = Some(self.dispatcher.start_scheduler());
        self.publish_status();
        Ok(addr)
    }

    /// Open the LAN port. A busy port (an old copy still closing, or
    /// another app) is retried, then the next ports are tried, so a
    /// busy port never takes the relay down with it.
    async fn listen(&self, cfg: &AgentConfig) -> std::io::Result<ServerHandle> {
        let mut last = None;
        for (port, tries) in std::iter::once((cfg.port, 6))
            .chain((1..=10).filter_map(|n| cfg.port.checked_add(n)).map(|p| (p, 1)))
        {
            for _ in 0..tries {
                let config = ServerConfig {
                    bind: SocketAddr::from(([0, 0, 0, 0], port)),
                    token: Some(cfg.pairing_code.clone()),
                    pc_name: self.pc_name.clone(),
                };
                match start_server(self.dispatcher.clone(), config).await {
                    Ok(server) => return Ok(server),
                    Err(e) => last = Some(e),
                }
                if tries > 1 {
                    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                }
            }
            self.dispatcher
                .log_connection("wifi_port_busy", &format!("Port {port} is in use."));
        }
        Err(last.unwrap_or_else(|| std::io::Error::other("no free port")))
    }

    pub async fn stop(&self) {
        if let Some(scheduler) = self.scheduler.lock().unwrap().take() {
            scheduler.abort();
        }
        if let Some(relay) = self.relay.lock().unwrap().take() {
            relay.stop().await;
        }
        if let Some(server) = self.server.lock().unwrap().take() {
            server.stop().await;
        }
        let _ = self.status_tx.send(AgentStatus::Stopped);
    }

    /// Restart after config changes (new code / relay URL / wake poll).
    pub async fn restart(&self) -> Result<SocketAddr, String> {
        self.stop().await;
        self.start().await
    }
}
