//! Le JavaScript d'un plugin : QuickJS (rquickjs) sur un fil à lui. Le plugin
//! n'y a que le langage et `thermobox` (prelude.js) ; ses appels partent vers
//! le fil de l'interface (`Outgoing`), qui les vérifie et répond.
//!
//! Bornes : 32 Mo de mémoire, 512 Ko de pile, 5 s de calcul d'affilée (au-delà,
//! QuickJS est interrompu et le plugin arrêté).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rquickjs::{CatchResultExt, Context, Function, Runtime};

/// Ce que le plugin envoie à l'application (JSON de prelude.js), ou son arrêt.
pub enum Outgoing {
    Message(String),
    Crashed(String),
}

/// Le fil d'un plugin en marche.
pub struct Js {
    tx: mpsc::Sender<String>,
    stop: Arc<AtomicBool>,
}

impl Js {
    /// Donne au plugin une réponse ou un événement (JSON).
    pub fn send(&self, json: String) {
        let _ = self.tx.send(json);
    }
}

impl Drop for Js {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Débloque l'attente du fil : il voit `stop` et se termine.
        let _ = self.tx.send(String::new());
    }
}

const PRELUDE: &str = include_str!("prelude.js");
const BUDGET_MS: u64 = 5_000;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Démarre le plugin : `meta` (son id, sa version, ses permissions) puis son code.
/// `out` reçoit ses appels, sur le fil de l'interface.
pub fn start(
    meta: serde_json::Value,
    code: String,
    file: String,
    out: nativeui::Sender<Outgoing>,
) -> Js {
    let (tx, rx) = mpsc::channel::<String>();
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    std::thread::Builder::new()
        .name(format!("plugin {}", meta["id"].as_str().unwrap_or("?")))
        // Une petite pile (QuickJS a la sienne, bornée à 512 Ko, dedans)
        .stack_size(1024 * 1024)
        .spawn(move || run(meta, code, file, rx, out, stopped))
        .ok();
    Js { tx, stop }
}

fn run(
    meta: serde_json::Value,
    code: String,
    file: String,
    rx: mpsc::Receiver<String>,
    out: nativeui::Sender<Outgoing>,
    stop: Arc<AtomicBool>,
) {
    let crash = |out: &nativeui::Sender<Outgoing>, m: String| {
        let _ = out.send(Outgoing::Crashed(m));
    };
    let rt = match Runtime::new() {
        Ok(r) => r,
        Err(e) => return crash(&out, e.to_string()),
    };
    // Léger : un plugin ne garde que ce dont il a besoin (le client reste petit en mémoire)
    rt.set_memory_limit(32 * 1024 * 1024);
    rt.set_max_stack_size(512 * 1024);
    // 0 : pas de calcul en cours ; sinon l'heure (ms) à laquelle il est interrompu.
    let deadline = Arc::new(AtomicU64::new(0));
    let d = deadline.clone();
    let st = stop.clone();
    rt.set_interrupt_handler(Some(Box::new(move || {
        let t = d.load(Ordering::Relaxed);
        st.load(Ordering::Relaxed) || (t != 0 && now_ms() > t)
    })));
    let ctx = match Context::full(&rt) {
        Ok(c) => c,
        Err(e) => return crash(&out, e.to_string()),
    };
    let budget =
        |on: bool| deadline.store(if on { now_ms() + BUDGET_MS } else { 0 }, Ordering::Relaxed);

    // Le prélude, puis le code du plugin
    budget(true);
    let started: Result<(), String> = ctx.with(|ctx| {
        let o = out.clone();
        let post = Function::new(ctx.clone(), move |json: String| {
            let _ = o.send(Outgoing::Message(json));
        })
        .map_err(|e| e.to_string())?;
        ctx.globals()
            .set("__post", post)
            .map_err(|e| e.to_string())?;
        let prelude = PRELUDE.replace("__META__", &meta.to_string());
        ctx.eval::<(), _>(prelude)
            .catch(&ctx)
            .map_err(|e| e.to_string())?;
        let wrapped = format!(";(function () {{\n{code}\n}}).call(undefined);");
        let mut opts = rquickjs::context::EvalOptions::default();
        opts.global = true;
        opts.strict = false;
        let _ = file;
        ctx.eval_with_options::<(), _>(wrapped, opts)
            .catch(&ctx)
            .map_err(|e| e.to_string())?;
        Ok(())
    });
    if let Err(e) = started {
        return crash(&out, e);
    }
    if let Err(e) = drain(&rt) {
        return crash(&out, e);
    }
    budget(false);

    // Réponses et événements, l'un après l'autre
    loop {
        let msg = match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(m) => m,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        if stop.load(Ordering::SeqCst) {
            return;
        }
        if msg.is_empty() {
            continue;
        }
        budget(true);
        let r: Result<(), String> = ctx.with(|ctx| {
            let f: Function = ctx.globals().get("__receive").map_err(|e| e.to_string())?;
            f.call::<_, ()>((msg,))
                .catch(&ctx)
                .map_err(|e| e.to_string())
        });
        let r = r.and_then(|_| drain(&rt));
        budget(false);
        if let Err(e) = r {
            if stop.load(Ordering::SeqCst) {
                return;
            }
            return crash(&out, e);
        }
    }
}

/// Les tâches en attente (promesses) jusqu'à la dernière.
fn drain(rt: &Runtime) -> Result<(), String> {
    loop {
        match rt.execute_pending_job() {
            Ok(true) => continue,
            Ok(false) => return Ok(()),
            Err(e) => {
                // Une promesse rejetée sans gestionnaire n'arrête pas le plugin ;
                // une interruption (trop de calcul) si.
                let s = format!("{e:?}");
                if s.contains("interrupted") {
                    return Err("interrupted: more than 5 s of computation".into());
                }
            }
        }
    }
}
