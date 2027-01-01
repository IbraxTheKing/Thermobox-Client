//! Préférences — `pages/preferences/` : enregistrées sur cet appareil et
//! appliquées tout de suite, en quatre groupes (Apparence, Utilitaire,
//! Notifications, Divers).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeui::prelude::*;

use chrono::Datelike;

use crate::app::OrToast;
use crate::app::{app, Page};
use crate::colors::{palette_color, DEFAULT_ACCENT, PALETTES};
use crate::i18n::{tr, tr1, tr2};
use crate::theme;
use crate::ui;

pub struct Preferences {
    root: ScrollArea,
    body: VBoxLayout,
    /// Pastilles d'accent : (choix, pastille) redessinées à chaque changement.
    swatches: RefCell<Vec<(String, Canvas)>>,
    /// Onglet : 0 tout, 1 apparence, 2 utilitaire, 3 notifications, 4 divers.
    tab: Cell<usize>,
    /// État des mises à jour du client (refait à chaque changement).
    updates: RefCell<Option<VBoxLayout>>,
    _view: View,
}

thread_local! {
    static PAGE: RefCell<Option<Rc<Preferences>>> = const { RefCell::new(None) };
}

fn page() -> Rc<Preferences> {
    PAGE.with(|p| p.borrow().clone().unwrap())
}

pub fn build() {
    let view = crate::views::view(nativeui::include_ui!("ui/views/preferences.nuiv"));
    let tabs: SegmentedControl = view.get("tabs");
    tabs.current_index_changed().connect(|i| {
        let p = page();
        p.tab.set(i.unwrap_or(0));
        p.render();
    });
    let me = Rc::new(Preferences {
        root: view.get("root"),
        body: view.get("body"),
        swatches: RefCell::new(Vec::new()),
        tab: Cell::new(0),
        updates: RefCell::new(None),
        _view: view,
    });
    PAGE.with(|p| *p.borrow_mut() = Some(me.clone()));
    // Changement du thème du système, de l'accent : les pastilles suivent.
    app().app.appearance_changed().connect(|_| {
        if let Some(p) = PAGE.with(|p| p.borrow().clone()) {
            p.redraw_swatches();
        }
    });
    crate::update::on_change(|| {
        if let Some(b) = page().updates.borrow().as_ref() {
            crate::pages::updates::fill(b);
        }
    });
    app().register("preferences", &tr("Préférences"), &me.root, me.clone());
}

impl Page for Preferences {
    fn show(&self, _arg: Option<i64>) {
        self.render();
    }
    fn title(&self, _arg: Option<i64>) -> Option<String> {
        Some(tr("Préférences"))
    }
}

/// Ligne de réglage : icône, titre, explication (et note), contrôle.
fn row<W: Widget>(icon: StandardIcon, title: &str, hint: &str, note: Option<(StandardIcon, String, bool)>, control: Option<&W>) -> HBoxLayout {
    let r = HBoxLayout::with_spacing(14);
    let i = Icon::sized(icon, 20);
    i.set_tone(Tone::Accent);
    i.set_valign(Align::Start);
    i.set_margins(Margins { left: 0, top: 2, right: 0, bottom: 0 });
    r.add_widget(&i);
    let text = VBoxLayout::with_spacing(3);
    text.add_widget(&Label::styled(title, TextStyle::Strong));
    if !hint.is_empty() {
        text.add_widget(&ui::dim(hint));
    }
    if let Some((ni, nt, off)) = note {
        let n = HBoxLayout::with_spacing(6);
        let ic = Icon::sized(ni, 14);
        ic.set_tone(if off { Tone::Warning } else { Tone::Accent });
        n.add_widget(&ic);
        let l = Label::styled(&nt, TextStyle::Caption);
        l.set_word_wrap(true);
        l.set_tone(if off { Tone::Warning } else { Tone::Accent });
        n.add_widget(&l);
        text.add_widget(&n);
    }
    text.set_hexpand(true);
    r.add_widget(&text);
    if let Some(c) = control {
        c.set_valign(Align::Center);
        r.add_widget(c);
    }
    r
}

const NO_CONTROL: Option<&Label> = None;

/// Ligne-lien (« À propos », « Tous les raccourcis »…) : toute la ligne est cliquable.
fn link_row(icon: StandardIcon, title: &str, hint: &str, on: impl Fn() + 'static) -> HBoxLayout {
    let r = row(icon, title, hint, None, NO_CONTROL);
    let chevron = Icon::new(StandardIcon::ChevronRight);
    chevron.set_tone(Tone::Dim);
    chevron.set_valign(Align::Center);
    r.add_widget(&chevron);
    r.set_tool_tip(title);
    r.on_click(on);
    r
}

fn segmented(labels: &[String], current: usize, on: impl Fn(usize) + 'static) -> SegmentedControl {
    let refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
    let s = SegmentedControl::new(&refs);
    s.set_current_index(Some(current));
    s.current_index_changed().connect(move |i| {
        if let Some(i) = i {
            on(*i);
        }
    });
    s
}

fn change(f: impl FnOnce(&mut crate::store::Preferences)) {
    let a = app();
    f(&mut a.prefs.borrow_mut());
    a.save_prefs();
}

impl Preferences {
    fn render(&self) {
        self.body.clear();
        self.swatches.borrow_mut().clear();
        *self.updates.borrow_mut() = None;
        // Onglets : tout, ou une seule section.
        let t = self.tab.get();
        if t == 0 || t == 1 {
            self.appearance();
        }
        if t == 0 || t == 2 {
            self.tools();
        }
        if (t == 0 || t == 3) && app().session().is_some() {
            self.notifications();
        }
        if t == 0 || t == 4 {
            self.updates();
            self.misc();
        }
    }

    // ── Apparence ──

    fn appearance(&self) {
        let a = app();
        let prefs = a.prefs.borrow().clone();
        let (card, v) = ui::panel(&tr("Apparence"));

        let themes = ["auto", "light", "dark"];
        let cur = themes.iter().position(|t| *t == prefs.theme).unwrap_or(0);
        let theme_icon = match prefs.theme.as_str() {
            "dark" => StandardIcon::Moon,
            "light" => StandardIcon::Sun,
            _ => if theme::dark() { StandardIcon::Moon } else { StandardIcon::Sun },
        };
        let seg = segmented(&[tr("Système"), tr("Clair"), tr("Sombre")], cur, move |i| {
            change(|p| p.theme = themes[i].to_string());
            page().render();
        });
        v.add_widget(&row(
            theme_icon,
            &tr("Thème"),
            &tr("« Système » suit le réglage clair ou sombre de l'appareil, aussi quand il change le soir."),
            None,
            Some(&seg),
        ));
        v.add_widget(&Separator::new());

        // Accent : vert ThermoBox, couleur du système, palettes.
        let accent_name = match prefs.accent.as_str() {
            "default" => tr("ThermoBox"),
            "system" => tr("Couleur du système"),
            id => PALETTES.iter().find(|p| p.id == id).map(|p| tr(p.label)).unwrap_or_default(),
        };
        let swatches = FlowLayout::new();
        swatches.set_spacing(8);
        let system = a.app.appearance().accent;
        let mut choices: Vec<(String, String, Option<Color>)> = vec![
            ("default".into(), tr("ThermoBox"), Some(DEFAULT_ACCENT)),
            ("system".into(), tr("Couleur du système"), system),
        ];
        let dark = theme::dark();
        for p in PALETTES.iter() {
            choices.push((p.id.into(), tr(p.label), Some(palette_color(p.h, p.c, dark))));
        }
        for (id, label, color) in choices {
            let sw = swatch(&id, color);
            sw.set_tool_tip(&label);
            let id2 = id.clone();
            let usable = id != "system" || system.is_some();
            if usable {
                sw.on_click(move || {
                    let id = id2.clone();
                    change(|p| p.accent = id);
                    page().render();
                });
            } else {
                sw.set_opacity(0.4);
            }
            swatches.add_widget(&sw);
            self.swatches.borrow_mut().push((id, sw));
        }
        let accent_box = VBoxLayout::with_spacing(8);
        accent_box.add_widget(&swatches);
        let note = if system.is_none() {
            Some((StandardIcon::Help, tr("Couleur du système : non communiquée par l'appareil."), true))
        } else if prefs.accent == "system" {
            Some((StandardIcon::Help, tr("Suit la couleur d'accent de l'appareil, aussi quand elle change."), false))
        } else {
            None
        };
        let r = row(
            StandardIcon::Palette,
            &tr1("Accent de couleur · {0}", &accent_name),
            &tr("Teinte du fond, des surfaces et des boutons. Les couleurs des états et des courbes ne changent pas."),
            note,
            NO_CONTROL,
        );
        let col = VBoxLayout::with_spacing(10);
        col.add_widget(&r);
        accent_box.set_margins(Margins { left: 34, top: 0, right: 0, bottom: 0 });
        col.add_widget(&accent_box);
        v.add_widget(&col);
        v.add_widget(&Separator::new());

        // Couleurs selon l'état (sans effet avec le style panneau).
        let panel = !a.home();
        let tint = Switch::new(prefs.tint && !panel);
        tint.set_enabled(!panel);
        tint.toggled().connect(|on| {
            let on = *on;
            change(|p| p.tint = on);
        });
        v.add_widget(&row(
            StandardIcon::Palette,
            &tr("Couleurs selon l'état"),
            &tr("La page prend la teinte de ce qui est affiché : verte pour une salle stable, orange en chauffe, rouge trop chaude. Désactivées, les couleurs restent les mêmes partout."),
            panel.then(|| (StandardIcon::Help, tr("Sans effet avec le style panneau de configuration choisi par l'administrateur."), true)),
            Some(&tint),
        ));

        if !panel {
            v.add_widget(&Separator::new());
            let modes = ["delta", "temperature"];
            let cur = modes.iter().position(|m| *m == prefs.home_colors).unwrap_or(0);
            let seg = segmented(&[tr("Écart"), tr("Température")], cur, move |i| change(|p| p.home_colors = modes[i].to_string()));
            v.add_widget(&row(
                StandardIcon::Sliders,
                &tr("Couleur des pièces"),
                &tr("Selon l'écart à l'objectif : vert quand la pièce est à la bonne température, bleu en dessous, orangé puis rouge au-dessus. Selon la température : du bleu frais au rouge, quel que soit l'objectif."),
                None,
                Some(&seg),
            ));
            v.add_widget(&Separator::new());
            let seasons = Switch::new(prefs.seasons);
            seasons.toggled().connect(|on| {
                let on = *on;
                change(|p| p.seasons = on);
            });
            let note = match (theme::season_of_today(), theme::next_season()) {
                (Some(s), _) => Some((StandardIcon::Calendar, tr1("En ce moment : {0}", theme::season_label(s)), false)),
                (None, Some((s, d))) => Some((
                    StandardIcon::Calendar,
                    tr2("Prochain : {0}, le {1}", theme::season_label(s), format!("{:02}/{:02}", d.day(), d.month())),
                    false,
                )),
                _ => None,
            };
            v.add_widget(&row(
                StandardIcon::Star,
                &tr("Thèmes de saison"),
                &tr("Noël, Halloween, Pâques, le Nouvel An… : l'application prend leurs couleurs et quelques décorations pendant ces jours-là, puis reprend son apparence habituelle. Les couleurs d'accent choisies ci-dessus restent prioritaires."),
                note,
                Some(&seasons),
            ));
        }

        // Windows : Mica / Acrylic de la fenêtre (Effets de transparence).
        if cfg!(target_os = "windows") {
            v.add_widget(&Separator::new());
            let blur = Switch::new(prefs.blur);
            blur.toggled().connect(|on| {
                let on = *on;
                change(|p| p.blur = on);
            });
            v.add_widget(&row(
                StandardIcon::Layers,
                &tr("Effets de transparence"),
                &tr("Le matériau de Windows (Mica) derrière la barre de navigation et la barre de titre. Désactivés, tout est opaque : un peu moins de travail pour la carte graphique."),
                None,
                Some(&blur),
            ));
        }
        // Thème personnalisé : une feuille .nuis par-dessus le style du client.
        let current = a.prefs.borrow().user_style.clone().filter(|p| !p.is_empty());
        let buttons = HBoxLayout::with_spacing(8);
        let choose = ui::button(StandardIcon::FolderOpen, &tr("Choisir…"), ButtonStyle::Tonal);
        choose.clicked().connect(|_| {
            let a = app();
            a.app.pick_file(&a.win, &tr("Thème personnalisé"), &[FileFilter::new(&tr("Styles NativeUI"), &["nuis"])], |path| {
                let Some(path) = path else { return };
                let p = path.display().to_string();
                match crate::views::set_user_style(Some(&p)) {
                    Ok(()) => {
                        change(|x| x.user_style = Some(p.clone()));
                        app().toast(&tr("Thème appliqué"), Tone::Neutral);
                    }
                    Err(e) => app().toast(&e, Tone::Error),
                }
                page().render();
            }).or_toast();
        });
        buttons.add_widget(&choose);
        if current.is_some() {
            let remove = ui::button(StandardIcon::Close, &tr("Retirer"), ButtonStyle::Flat);
            remove.clicked().connect(|_| {
                let _ = crate::views::set_user_style(None);
                change(|x| x.user_style = None);
                page().render();
            });
            buttons.add_widget(&remove);
        }
        let hint = match &current {
            Some(p) => tr1("{0} — appliqué par-dessus le style du client, et relu dès qu'il change.", p),
            None => tr("Une feuille de style NativeUI (.nuis) appliquée par-dessus le style du client : couleurs, marges, typographie, avec des blocs @platform et @scheme."),
        };
        v.add_widget(&row(StandardIcon::Edit, &tr("Thème personnalisé"), &hint, None, Some(&buttons)));
        self.body.add_widget(&card);
    }

    fn redraw_swatches(&self) {
        let current = app().prefs.borrow().accent.clone();
        for (id, c) in self.swatches.borrow().iter() {
            let _ = (id, &current);
            c.update();
        }
    }

    // ── Utilitaire ──

    fn tools(&self) {
        let a = app();
        let prefs = a.prefs.borrow().clone();
        let (card, v) = ui::panel(&tr("Utilitaire"));
        let system_name = if a.app.locale().to_lowercase().starts_with("fr") { "Français" } else { "English" };
        let langs = ["auto", "fr", "en"];
        let cur = langs.iter().position(|l| *l == prefs.language).unwrap_or(0);
        let seg = segmented(&[tr1("Système ({0})", system_name), "Français".into(), "English".into()], cur, move |i| {
            let lang = langs[i].to_string();
            if app().prefs.borrow().language == lang {
                return;
            }
            change(|p| p.language = lang);
            ui::confirm(
                &tr("Redémarrer Thermobox"),
                &tr("L'application redémarre dans la langue choisie."),
                &tr("Redémarrer"),
                false,
                crate::restart,
            );
        });
        v.add_widget(&row(
            StandardIcon::Globe,
            &tr("Langue"),
            &tr("« Système » suit la langue de l'appareil : français s'il est en français, anglais sinon. L'application redémarre dans la langue choisie."),
            None,
            Some(&seg),
        ));
        v.add_widget(&Separator::new());
        let units = ["C", "F"];
        let cur = if prefs.unit == "F" { 1 } else { 0 };
        let seg = segmented(&["°C".into(), "°F".into()], cur, move |i| change(|p| p.unit = units[i].to_string()));
        v.add_widget(&row(
            StandardIcon::Thermometer,
            &tr("Unité des températures"),
            &tr("Affichage et saisie des températures et des consignes. Elles restent enregistrées en Celsius : les autres utilisateurs gardent leur unité."),
            None,
            Some(&seg),
        ));
        v.add_widget(&Separator::new());
        let kb = Switch::new(prefs.keyboard);
        kb.toggled().connect(|on| {
            let on = *on;
            change(|p| p.keyboard = on);
            app().shortcuts_changed();
            page().render();
        });
        v.add_widget(&row(
            StandardIcon::Keyboard,
            &tr("Raccourcis clavier"),
            &tr("Naviguer, chercher, revenir à l'aperçu… sans la souris. F1 affiche la liste depuis n'importe quelle page."),
            None,
            Some(&kb),
        ));
        if prefs.keyboard {
            v.add_widget(&link_row(
                StandardIcon::Grid,
                &tr("Tous les raccourcis"),
                &tr("La liste des touches ; aussi avec F1"),
                ui::shortcuts_dialog,
            ));
        }
        self.body.add_widget(&card);
    }

    // ── Notifications ──

    fn notifications(&self) {
        let a = app();
        let prefs = a.prefs.borrow().clone();
        let (card, v) = ui::panel(&tr("Notifications"));
        let on = Switch::new(prefs.notifications);
        on.toggled().connect(|on| {
            let on = *on;
            change(|p| p.notifications = on);
            if on {
                crate::notify::start();
            } else {
                crate::notify::stop();
            }
            page().render();
        });
        v.add_widget(&row(
            StandardIcon::Bell,
            &tr("Notifications de consigne"),
            &tr("Prévient quand une salle atteint sa consigne ou s'en éloigne (trop chaude, ou en dessous) pendant au moins 10 minutes. Tant que l'application est ouverte, même en arrière-plan."),
            None,
            Some(&on),
        ));
        if prefs.notifications {
            v.add_widget(&Separator::new());
            let status = crate::notify::LAST.with(|l| l.borrow().clone());
            let hint = match status {
                Some((at, _, Some(err))) => tr2("Dernière vérification à {0} : échec ({1})", at, err),
                Some((at, 0, None)) => tr1("Dernière vérification à {0} : aucun changement", at),
                Some((at, n, None)) => tr2("Dernière vérification à {0} : {1} changement(s) notifié(s)", at, n),
                None => tr("Envoie une notification maintenant, pour voir si le système l'affiche."),
            };
            let test = ui::button(StandardIcon::Bell, &tr("Envoyer"), ButtonStyle::Tonal);
            test.clicked().connect(|_| {
                crate::notify::test();
                app().toast(&tr("Notification envoyée"), Tone::Success);
            });
            v.add_widget(&row(StandardIcon::Upload, &tr("Tester"), &hint, None, Some(&test)));
            v.add_widget(&Separator::new());
            let modes = ["favorites", "all"];
            let cur = modes.iter().position(|m| *m == prefs.notify_rooms).unwrap_or(0);
            let seg = segmented(&[tr("Favoris"), tr("Toutes")], cur, move |i| change(|p| p.notify_rooms = modes[i].to_string()));
            v.add_widget(&row(
                StandardIcon::Star,
                &tr("Salles suivies"),
                &tr("Les salles en favoris, ou toutes celles que tu peux voir."),
                None,
                Some(&seg),
            ));
        }
        self.body.add_widget(&card);
    }

    // ── Mises à jour du client ──

    fn updates(&self) {
        let (card, v) = ui::panel(&tr("Mises à jour"));
        let state = VBoxLayout::with_spacing(8);
        crate::pages::updates::fill(&state);
        v.add_widget(&state);
        *self.updates.borrow_mut() = Some(state);

        v.add_widget(&Separator::new());
        // Canal : jusqu'à quel type de préversion proposer.
        use crate::update::Kind;
        let kinds = [Kind::Stable, Kind::Beta, Kind::Alpha, Kind::Nightly];
        let labels: Vec<String> = kinds.iter().map(|k| crate::pages::updates::channel_name(*k)).collect();
        let current = match crate::update::channel() {
            Kind::Stable => 0,
            Kind::Rc | Kind::Beta => 1,
            Kind::Alpha => 2,
            Kind::Nightly => 3,
        };
        let seg = segmented(&labels, current, move |i| {
            let k = kinds[i.min(kinds.len() - 1)];
            change(|p| p.update_channel = Some(k.key().to_string()));
            crate::update::channel_changed();
        });
        v.add_widget(&row(
            StandardIcon::Download,
            &tr("Canal"),
            &tr("Stable : les versions publiées. Bêta : aussi les bêtas et les RC. Alpha : aussi les alphas. Nightly : chaque nuit, la version en cours de développement."),
            None,
            Some(&seg),
        ));
        let auto = Switch::new(app().prefs.borrow().update_check);
        auto.toggled().connect(|on| {
            let on = *on;
            change(|p| p.update_check = on);
            if on {
                crate::update::check(false);
            }
        });
        v.add_widget(&row(
            StandardIcon::Refresh,
            &tr("Rechercher automatiquement"),
            &tr("Au démarrage puis une fois par jour, sur GitHub"),
            None,
            Some(&auto),
        ));
        self.body.add_widget(&card);
    }

    // ── Divers ──

    fn misc(&self) {
        let (card, v) = ui::panel(&tr("Divers"));
        v.add_widget(&link_row(
            StandardIcon::Info,
            &tr("À propos de Thermobox"),
            &tr("Versions du client et du serveur, code source, crédits"),
            || app().goto("about", None),
        ));
        if app().session().is_some() {
            v.add_widget(&link_row(
                StandardIcon::Lightbulb,
                &tr("Revoir le guide de démarrage"),
                &tr("Les pages de ThermoBox et ce que ton rôle permet d'y faire"),
                crate::guide::start,
            ));
        }
        v.add_widget(&Separator::new());
        let on = crate::plugins::enabled();
        let sw = Switch::new(on);
        sw.toggled().connect(|on| {
            crate::plugins::set_support(*on);
            Timer::single_shot(0, || page().render());
        });
        v.add_widget(&row(
            StandardIcon::Extensions,
            &tr("Support des plugins"),
            &tr("Sur cet appareil. Désactivé, rien des plugins n'est chargé ; ceux déjà installés sont gardés."),
            None,
            Some(&sw),
        ));
        if on && app().session().is_some() {
            v.add_widget(&link_row(
                StandardIcon::Extensions,
                &tr("Plugins"),
                &tr("Ceux de cet appareil et du serveur"),
                || app().goto("plugins", None),
            ));
        }
        v.add_widget(&ui::dim(&tr1("Enregistré sur cet appareil uniquement. Interface : {0}.", platform())));
        self.body.add_widget(&card);
    }
}

fn platform() -> String {
    format!("{} · NativeUI ({})", crate::platform_name(), app().app.capabilities().toolkit)
}

/// Pastille d'accent : disque de la couleur, coche si c'est le choix courant.
fn swatch(id: &str, color: Option<Color>) -> Canvas {
    let c = Canvas::new();
    c.set_cursor(CursorShape::Default);
    c.set_minimum_size(30, 30);
    let id = id.to_string();
    c.on_draw(move |w, h| {
        let a = app();
        let chosen = a.prefs.borrow().accent == id;
        let col = color.or_else(|| a.app.appearance().accent).unwrap_or(Color::rgb(0x88, 0x88, 0x88));
        let mut d = Drawing::new();
        let (cx, cy, r) = (w / 2.0, h / 2.0, w.min(h) / 2.0 - 2.0);
        if chosen {
            d.stroke(Path::circle(cx, cy, r + 1.0), Stroke::new(2.0, col));
            d.fill(Path::circle(cx, cy, r - 3.0), col);
            let fg = if col.luminance() > 0.5 { Color::hex("#1b1b1b") } else { Color::hex("#ffffff") };
            let mut p = Path::new();
            p.move_to(cx - r * 0.35, cy).line_to(cx - r * 0.08, cy + r * 0.28).line_to(cx + r * 0.4, cy - r * 0.3);
            let mut st = Stroke::new(2.0, fg);
            st.cap = LineCap::Round;
            st.join = LineJoin::Round;
            d.stroke(p, st);
        } else {
            d.fill(Path::circle(cx, cy, r), col);
        }
        if id == "system" {
            // Petit écran : la couleur du système.
            let fg = if col.luminance() > 0.5 { Color::hex("#1b1b1b") } else { Color::hex("#ffffff") };
            if !chosen {
                d.stroke(Path::rounded_rect(Rect { x: cx - r * 0.45, y: cy - r * 0.35, width: r * 0.9, height: r * 0.6 }, 2.0), Stroke::new(1.5, fg));
            }
        }
        d
    });
    c
}
