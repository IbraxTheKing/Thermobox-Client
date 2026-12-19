//! Guide de démarrage — `core/onboarding.ts`, `ui/onboarding-guide.ts` :
//! montré une fois par compte sur cet appareil après la première connexion,
//! passable à chaque étape (Échap aussi), rejoué depuis Préférences › Divers.
//! Les étapes dépendent du rôle du compte. La rubrique dont parle une étape
//! est sélectionnée dans la navigation pendant qu'elle est affichée.

use std::cell::{Cell, RefCell};

use nativeui::prelude::*;

use crate::api::models::UserRole;
use crate::app::app;
use crate::i18n::{tr, tr1};

/// Relevé quand le guide change assez pour être remontré à tous.
const VERSION: u32 = 1;

struct Step {
    icon: StandardIcon,
    title: String,
    text: String,
    /// Rubrique de la navigation dont parle l'étape.
    target: Option<&'static str>,
}

thread_local! {
    static OPEN: RefCell<Option<Dialog>> = const { RefCell::new(None) };
    static INDEX: Cell<usize> = const { Cell::new(0) };
}

fn steps() -> Vec<Step> {
    let a = app();
    let Some(s) = a.session() else { return Vec::new() };
    let role = s.role();
    let manager = matches!(role, UserRole::Admin | UserRole::Manager);
    let admin = role == UserRole::Admin;
    let name = s.user.first_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| s.user.username.clone());
    let mut v = vec![
        Step {
            icon: StandardIcon::Sun,
            title: tr1("Bienvenue, {0}", name),
            text: tr("ThermoBox montre la température de chaque salle, en direct, et ce qu'elle devrait être. Voici l'essentiel en quelques étapes : tu peux passer ce guide à tout moment."),
            target: None,
        },
        Step {
            icon: StandardIcon::Grid,
            title: tr("L'aperçu"),
            text: tr("Une carte par salle, de la couleur de son état : à la bonne température, en chauffe, trop chaude. Touche une carte pour ouvrir la salle, son étoile pour la mettre dans tes favoris, en haut de l'aperçu."),
            target: Some("overview"),
        },
        Step {
            icon: StandardIcon::Home,
            title: tr("Une salle"),
            text: if manager {
                tr("La température de la salle, sa consigne et sa courbe des dernières heures. Tu peux changer sa consigne : celle d'un bâtiment ou d'un étage vaut pour tout ce qu'il contient.")
            } else {
                tr("La température de la salle, sa consigne (la température voulue) et sa courbe des dernières heures. Les consignes sont réglées par les gestionnaires.")
            },
            target: None,
        },
        Step {
            icon: StandardIcon::Chart,
            title: tr("L'historique"),
            text: tr("Les courbes de plusieurs salles sur la période de ton choix, pour comparer ou retrouver ce qui s'est passé."),
            target: Some("measurements"),
        },
        Step {
            icon: StandardIcon::Building,
            title: tr("Bâtiments et salles"),
            text: tr("Tous les bâtiments, étages et salles que tu peux voir, rangés comme ils sont sur place."),
            target: Some("rooms"),
        },
    ];
    if manager {
        v.push(Step {
            icon: StandardIcon::Sliders,
            title: tr("Gérer"),
            text: if admin {
                tr("Les salles, étages et bâtiments : les créer, les ranger, changer les consignes de plusieurs salles à la fois, voir leurs boîtiers de mesure.")
            } else {
                tr("Les consignes de plusieurs salles à la fois, et les boîtiers de mesure de chaque salle, avec leur dernière mesure.")
            },
            target: Some("management"),
        });
    }
    if admin {
        v.push(Step {
            icon: StandardIcon::Users,
            title: tr("Les comptes"),
            text: tr("Dans Gérer › Utilisateurs et groupes : crée des comptes un par un, ou importe-les d'un fichier Excel ou CSV (chacun reçoit un mot de passe provisoire à changer). Donne-leur des accès par bâtiment, étage ou salle, ou par groupes."),
            target: Some("management"),
        });
        v.push(Step {
            icon: StandardIcon::Server,
            title: tr("Le serveur"),
            text: tr("Les mises à jour de ThermoBox, le logo et les limites de température de l'installation."),
            target: Some("server"),
        });
    }
    v.push(Step {
        icon: StandardIcon::Bell,
        title: tr("Tes préférences"),
        text: tr("Thème, couleurs, unité, langue, et les notifications quand une salle s'écarte de sa consigne."),
        target: Some("preferences"),
    });
    v.push(Step {
        icon: StandardIcon::Check,
        title: tr("C'est tout !"),
        text: tr("Tu peux revoir ce guide quand tu veux dans Préférences › Divers."),
        target: None,
    });
    v
}

fn guided_key() -> Option<String> {
    app().session().map(|s| format!("{}@{}", s.key, VERSION))
}

/// Après l'ouverture d'un compte : le guide s'il n'a pas encore été vu ici.
pub fn maybe_start() {
    let a = app();
    let Some(s) = a.session() else { return };
    if s.user.must_change_password == Some(true) {
        return;
    }
    let Some(key) = guided_key() else { return };
    if a.prefs.borrow().guided.contains(&key) {
        return;
    }
    // Un peu après l'apparition de la première page.
    let t = Timer::with_interval(700);
    let t2 = t.clone();
    t.timeout().connect(move |_| {
        t2.stop();
        start();
    });
    t.start();
}

/// Depuis Préférences : depuis sa première étape.
pub fn start() {
    if OPEN.with(|o| o.borrow().is_some()) {
        return;
    }
    INDEX.with(|i| i.set(0));
    let d = Dialog::new(&app().win, &tr("Guide de démarrage"));
    d.set_width(440);
    d.response().connect(|r| match r.as_str() {
        "skip" | "done" => done(),
        "prev" => go(INDEX.with(|i| i.get()).saturating_sub(1)),
        _ => go(INDEX.with(|i| i.get()) + 1),
    });
    d.rejected().connect(|_| done());
    OPEN.with(|o| *o.borrow_mut() = Some(d.clone()));
    render();
    d.show();
}

fn go(i: usize) {
    let n = steps().len();
    INDEX.with(|x| x.set(i.min(n.saturating_sub(1))));
    render();
}

fn render() {
    let Some(d) = OPEN.with(|o| o.borrow().clone()) else { return };
    let steps = steps();
    if steps.is_empty() {
        done();
        return;
    }
    let i = INDEX.with(|x| x.get()).min(steps.len() - 1);
    let s = &steps[i];
    let last = i + 1 == steps.len();
    let role = match app().session().map(|s| s.role()) {
        Some(UserRole::Admin) => tr("Compte administrateur"),
        Some(UserRole::Manager) => tr("Compte gestionnaire"),
        _ => tr("Compte lecteur"),
    };
    let v = VBoxLayout::with_spacing(10);
    let art = Icon::sized(s.icon, 40);
    art.set_tone(Tone::Accent);
    art.set_halign(Align::Start);
    v.add_widget(&art);
    let r = Label::styled(&role, TextStyle::Caption);
    r.set_tone(Tone::Accent);
    v.add_widget(&r);
    v.add_widget(&Label::styled(&s.title, TextStyle::Title));
    let t = Label::new(&s.text);
    t.set_word_wrap(true);
    v.add_widget(&t);
    // Points d'étape.
    let dots = Canvas::new();
    dots.set_cursor(CursorShape::Default);
    dots.set_minimum_size(steps.len() as i32 * 16, 12);
    let n = steps.len();
    dots.on_draw(move |_, h| {
        let mut dr = Drawing::new();
        let accent = crate::theme::accent_shown();
        for k in 0..n {
            let on = k == i;
            let c = if on { accent } else { accent.with_alpha(70) };
            dr.fill(Path::circle(6.0 + k as f64 * 16.0, h / 2.0, if on { 4.5 } else { 3.5 }), c);
        }
        dr
    });
    v.add_widget(&dots);
    d.clear_content();
    d.set_content(&v);
    let mut buttons = Vec::new();
    if !last {
        buttons.push(ContentButton::new("skip", &tr("Passer le guide"), ButtonRole::Cancel));
    }
    if i > 0 {
        buttons.push(ContentButton::new("prev", &tr("Précédent"), ButtonRole::Normal));
    }
    buttons.push(if last {
        ContentButton::new("done", &tr("C'est parti"), ButtonRole::Default)
    } else {
        ContentButton::new("next", &tr("Suivant"), ButtonRole::Default)
    });
    d.set_buttons(buttons);
    // La rubrique dont parle l'étape, montrée dans la navigation.
    let a = app();
    match s.target {
        Some(page) => a.win.highlight_navigation(Some(page)),
        None => a.win.highlight_navigation(None),
    }
}

/// Terminé ou passé : plus montré à ce compte sur cet appareil.
fn done() {
    if let Some(d) = OPEN.with(|o| o.borrow_mut().take()) {
        d.close();
    }
    let a = app();
    a.win.highlight_navigation(None);
    if let Some(key) = guided_key() {
        let mut p = a.prefs.borrow_mut();
        if !p.guided.contains(&key) {
            p.guided.push(key);
        }
        drop(p);
        a.prefs.borrow().save();
    }
}
