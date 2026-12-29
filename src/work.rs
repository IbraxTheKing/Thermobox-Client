//! Le travail hors du fil de l'interface (réseau, images), partagé par
//! l'application d'ordinateur et celle de téléphone.

use std::cell::RefCell;

/// Travail en arrière-plan, puis `done` sur le fil de l'interface.
pub fn spawn<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) + 'static) {
    let (tx, rx) = nativeui::channel::<T>();
    let done = RefCell::new(Some(done));
    rx.attach(move |v| {
        if let Some(d) = done.borrow_mut().take() {
            d(v)
        }
    });
    pool().send(Box::new(move || {
        let _ = tx.send(work());
    }));
}

/// Travail en arrière-plan : un petit nombre de fils fixes au lieu d'un
/// fil par requête. Avec un gros serveur (des milliers de salles, des
/// millions de mesures), des centaines de requêtes simultanées faisaient
/// tomber l'application ; ici elles attendent leur tour.
const WORKERS: usize = 6;

type Job = Box<dyn FnOnce() + Send>;

struct Pool {
    tx: std::sync::Mutex<std::sync::mpsc::Sender<Job>>,
}

impl Pool {
    fn send(&self, job: Job) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(job);
        }
    }
}

fn pool() -> &'static Pool {
    static POOL: std::sync::OnceLock<Pool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
        for i in 0..WORKERS {
            let rx = rx.clone();
            let _ = std::thread::Builder::new().name(format!("thermobox-{i}")).spawn(move || loop {
                let job = match rx.lock() {
                    Ok(r) => r.recv(),
                    Err(_) => return,
                };
                match job {
                    // Une panique dans un travail ne tue pas le fil.
                    Ok(j) => {
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(j));
                    }
                    Err(_) => return,
                }
            });
        }
        Pool { tx: std::sync::Mutex::new(tx) }
    })
}
