#!/usr/bin/env python3
"""Memory and processor of an app, all its processes together (Linux).

  scripts/measure.py SECONDS COMMAND…

Waits 20 s for the app to settle (log in meanwhile if it asks), then measures it for SECONDS doing
nothing. Memory: PSS of the process and its children (WebKit runs several), so that what they share
is counted once. The same way for the native client and for the Tauri one.
"""
import os, subprocess, sys, time

seconds, cmd = int(sys.argv[1]), sys.argv[2:]
settle = int(os.environ.get('SETTLE', '20'))


def tree(root):
    parent = {}
    for p in filter(str.isdigit, os.listdir('/proc')):
        try:
            parent[int(p)] = int(open(f'/proc/{p}/stat').read().rsplit(')', 1)[1].split()[1])
        except OSError:
            pass
    out = [root]
    for x in out:
        out += [p for p, q in parent.items() if q == x]
    return out


def pss(pids):
    total = {}
    for p in pids:
        try:
            name = open(f'/proc/{p}/comm').read().strip()
            kb = next(int(l.split()[1]) for l in open(f'/proc/{p}/smaps_rollup') if l.startswith('Pss:'))
            total[f'{name}:{p}'] = kb / 1024
        except (OSError, StopIteration):
            pass
    return total


def cpu(pids):
    t = 0
    for p in pids:
        try:
            f = open(f'/proc/{p}/stat').read().rsplit(')', 1)[1].split()
            t += int(f[11]) + int(f[12])
        except OSError:
            pass
    return t / os.sysconf('SC_CLK_TCK')


app = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
time.sleep(settle)
pids = tree(app.pid)
start, before = cpu(pids), time.time()
time.sleep(seconds)
used = (cpu(tree(app.pid)) - start) / (time.time() - before) * 100
mem = pss(tree(app.pid))
print(f'memory {sum(mem.values()):.0f} MB in {len(mem)} process(es) | processor so far {start:.1f} s, then {used:.2f} % of a core')
print('  ' + ', '.join(f'{k.split(":")[0]} {v:.0f}' for k, v in mem.items()))
if os.environ.get('SHOT'):
    subprocess.run(['import', '-window', 'root', os.environ['SHOT']])
app.terminate()
