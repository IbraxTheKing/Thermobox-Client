#!/usr/bin/env python3
"""Uses the app on a real Android (emulator or phone, through adb) and takes screenshots.

  parcours.py SERVER OUT        (server as the device sees it)

Fails if a screen is missing or if the app stops. Writes OUT/*.png and OUT/memoire.md.
"""
import re, subprocess, sys, time, xml.etree.ElementTree as ET
from pathlib import Path

APP = 'fr.ibrax.thermobox.nativeui'
server, out = sys.argv[1], Path(sys.argv[2])
out.mkdir(parents=True, exist_ok=True)
notes = []


def adb(*a, **k):
    return subprocess.run(['adb', *a], capture_output=True, timeout=90, **k).stdout


def sh(cmd):
    return adb('shell', cmd).decode(errors='replace')


def nodes():
    for _ in range(4):
        sh('uiautomator dump /sdcard/ui.xml')
        x = adb('exec-out', 'cat', '/sdcard/ui.xml')
        try:
            return list(ET.fromstring(x.decode(errors='replace')).iter('node'))
        except ET.ParseError:
            time.sleep(1)
    return []


def center(n):
    a, b, c, d = map(int, re.findall(r'\d+', n.get('bounds')))
    return (a + c) // 2, (b + d) // 2


def clear_system_alert(l):
    """Closes « … isn't responding » of an app of the emulator, opened before the settings below."""
    who = next((n.get('text') for n in l if "isn't responding" in (n.get('text') or '')), None)
    if not who:
        return False
    if 'thermobox' in who.lower():
        shot('echec')
        sys.exit(who)
    x, y = center(next(n for n in l if n.get('text') == 'Close app'))
    print('closed:', who)
    sh(f'input tap {x} {y}')
    time.sleep(2)
    return True


def find(*texts, exact=True):
    l = nodes()
    if clear_system_alert(l):
        l = nodes()
    for n in l:
        for v in (n.get('text') or '', n.get('content-desc') or ''):
            if any(v == t if exact else t in v for t in texts):
                return n


def wait(*texts, exact=True, seconds=25):
    end = time.time() + seconds
    while time.time() < end:
        n = find(*texts, exact=exact)
        if n is not None:
            return n
        time.sleep(1)
    shot('echec')
    print([n.get('text') or n.get('content-desc') for n in nodes() if n.get('text') or n.get('content-desc')])
    sys.exit(f'not on the screen: {texts}')


def tap(*texts, exact=True):
    x, y = center(wait(*texts, exact=exact))
    sh(f'input tap {x} {y}')
    time.sleep(2)


def hold(*texts):
    x, y = center(wait(*texts))
    sh(f'input swipe {x} {y} {x} {y} 900')
    time.sleep(1)


def back():
    sh('input keyevent 4')
    time.sleep(1.5)


def shot(name):
    (out / f'{name}.png').write_bytes(adb('exec-out', 'screencap', '-p'))


def alive():
    if not sh(f'pidof {APP}').strip():
        print(sh('logcat -d -s NativeUI AndroidRuntime DEBUG | tail -60'))
        sys.exit('the app stopped')


def memory(package, name):
    m = re.search(r'TOTAL PSS:\s+(\d+)', sh(f'dumpsys meminfo {package}'))
    if m:
        notes.append(f'| {name} | {int(m[1]) / 1024:.0f} MB |')


def step(name, *check, exact=True):
    if check:
        wait(*check, exact=exact)
    time.sleep(1)
    alive()
    shot(name)


print(sh('getprop ro.build.version.release'), sh('wm size'))
# The emulator's own apps may hang: their dialogs would cover the screen
sh('settings put global hide_error_dialogs 1; settings put global window_animation_scale 1; logcat -c')
start = sh(f'am start -W -n {APP}/ax.ibr.nativeui.NativeUiActivity')
t = re.search(r'TotalTime: (\d+)', start)
print(start)
step('01-connexion', 'Sign in', 'Se connecter')
fields = [n for n in nodes() if n.get('class') == 'android.widget.EditText']
for n, text in zip(fields[:3], (server, 'admin', 'admin1234')):
    # The keyboard moves the fields: found again each time
    i = fields.index(n)
    now = [m for m in nodes() if m.get('class') == 'android.widget.EditText']
    x, y = center(now[i])
    sh(f'input tap {x} {y}')
    time.sleep(1)
    sh(f"input text '{text}'")
    time.sleep(1)
shot('02-clavier')
sh('input keyevent 66')  # Enter: as the key of the keyboard
time.sleep(6)
wait('Skip the guide', 'Passer le guide')
shot('02b-guide')
tap('Skip the guide', 'Passer le guide')
step('03-apercu', 'Overview', 'Aperçu')
time.sleep(15)
memory(APP, 'NativeUI, overview')
tap('Salle 101', exact=False)
step('04-salle')
tap('Raise the setpoint', 'Augmenter la consigne')
tap('Set to', 'Régler sur', exact=False)
shot('05-consigne')
sh('input swipe 500 1500 500 500 300')
step('06-salle-bas')
back()
step('07-retour', 'Overview', 'Aperçu')
tap('Measurements', 'Mesures')
time.sleep(3)
step('08-mesures')
tap('Manage', 'Gérer')
step('09-gerer', 'Bâtiment A')
tap('Bâtiment A')
step('09a-batiment', 'Étage 1')
tap('Étage 1')
step('09b-etage', 'Salle 101')
hold('Salle 101')
step('09c-selection')
back()  # drops the selection, stays on the floor
tap('Salle 101')
step('09d-salle', 'Boîtier 101-A')
back()
tap('Edit', 'Modifier')
step('09e-element')
for _ in range(3):
    back()
tap('Boxes', 'Boîtiers')
step('09f-boitiers')
back()
tap('Accounts', 'Comptes')
step('10-comptes')
tap('camille')
step('10b-compte')
back()
back()
tap('More', 'Plus')
step('11-plus')
tap('Server', 'Serveur')
step('12-serveur')
for i, texts in enumerate((('Alerts', 'Alertes'), ('Updates', 'Mises à jour'), ('Resources', 'Ressources'), ('Server settings', 'Réglages du serveur'))):
    tap(*texts)
    time.sleep(6 if i == 2 else 1)
    step(f'12{"bcde"[i]}-{("alertes", "versions", "ressources", "reglages")[i]}')
    back()
back()
tap('Preferences', 'Préférences')
step('13-preferences')
back()
sh('cmd uimode night yes')
time.sleep(3)
step('14-plus-sombre')
tap('Overview', 'Aperçu')
step('15-apercu-sombre')
sh('settings put system accelerometer_rotation 0; settings put system user_rotation 1')
time.sleep(3)
step('16-paysage')
sh('settings put system user_rotation 0; cmd uimode night no; settings put system font_scale 1.5')
time.sleep(3)
step('17-grand-texte')
sh('settings put system font_scale 1.0')
sh('input keyevent 3')  # Home, then back to the app
time.sleep(3)
sh(f'am start -n {APP}/ax.ibr.nativeui.NativeUiActivity')
step('18-reprise', 'Overview', 'Aperçu')
time.sleep(10)
memory(APP, 'NativeUI, after the visit')
if t:
    notes.append(f'| NativeUI, start to first screen | {t[1]} ms |')
(out / 'memoire.md').write_text('\n'.join(notes) + '\n')
(out / 'logcat.txt').write_text(sh('logcat -d -s NativeUI AndroidRuntime'))
print('\n'.join(notes), '\nOK')
