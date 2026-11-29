#!/usr/bin/env python3
"""Turns the reds of an oracle run into pending tests, for the re-pin of the oracle to 0.172.

    python3 -I tools/rtwk-port/oracle-0172/pend.py JUNIT [--apply]

JUNIT is the junit file of a `--profile oracle` run. A red test (a failure that is no PENDING / TODO marker) is
explained when the oracle 0.172 changed its test body or a snapshot it asserts (against the oracle of 0.170,
git archive of OLD_REF), or when a snapshot it names is gone. An explained red gets, first in its body,
`kit::pending(kit::Owner::X, "oracle 0.172 changed ...: <what failed>")` (the test body keeps running under
KIT_PROBE_PENDING=1, so it is un-pended when the port catches up). A red nothing in the oracle explains is
listed as UNEXPLAINED and left alone: that one is a bug of the port or of the re-pin, not a pending.
Without --apply it only prints. A second run changes nothing (a pended test is no longer red).
"""
import importlib.util
import os
import re
import sys
import xml.etree.ElementTree as ET

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location('sync', os.path.join(HERE, 'sync.py'))
sync = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sync)
sh = sync.sh
CRATE = sync.CRATE
norm = lambda b: re.sub(r'\s+', ' ', b)


def snap_bodies(root):
    out = {}
    for r, _, names in os.walk(root):
        for n in names:
            if n.endswith('.snap'):
                text = open(os.path.join(r, n), encoding='utf-8').read()
                out[n[:-5]] = text.split('\n---\n', 1)[-1]
    return out


def reds(path):
    out = []
    for case in ET.parse(path).getroot().iter('testcase'):
        shard, _, test = case.get('name', '').partition('::')
        failure = case.find('failure')
        if failure is None:
            failure = case.find('error')
        if not test or failure is None:
            continue
        text = '\n'.join([failure.text or '', case.findtext('system-out') or '', case.findtext('system-err') or ''])
        if re.search(r'PENDING\[|TODO\[port\]', text):
            continue
        lines = [l.strip() for l in (failure.text or failure.get('message') or '').split('\n') if l.strip()]
        first = next((l for l in lines if not l.startswith("thread '")), '')
        first = re.sub(r'^assertion failed: `\(left == right\)`: ', '', first)
        out.append((shard, test, first, text))
    return out


def main(junit, apply):
    plan = {}
    sh.main(False, plan)
    new_files, new_snaps = plan['files'], plan['snaps']
    new_bodies = snap_bodies(sh.ORACLE)
    with sync.old_oracle() as root:
        keep = sh.ORACLE
        sh.ORACLE = root
        try:
            old_files, old_snaps, _n = sh.scan()
            old_bodies = snap_bodies(root)
        finally:
            sh.ORACLE = keep
    old_by_name = {}
    for rel, tests in old_files.items():
        for t in tests:
            old_by_name.setdefault(t['name'], []).append((rel, t))
    # shard -> test -> (manifest oracle file, oracle name, owner)
    where = {}
    for shard in plan['shards']:
        text = open(os.path.join(CRATE, 'tests/oracle/%s.rs' % shard['id']), encoding='utf-8').read().split('\n')
        for i, ln in enumerate(text):
            m = sync.MAN.match(ln)
            if m:
                j = i
                while not text[j].startswith('fn '):
                    j += 1
                fn = re.match(r'fn (\w+)\(', text[j]).group(1)
                where[(shard['id'], fn)] = (m.group(1), re.search(r'owner=([\w-]+)', ln).group(1))
    edits, unexplained = {}, []
    for shard, test, first, text in reds(junit):
        loc = where.get((shard, test))
        why = None
        if loc:
            rel, owner = loc
            stem = sync.STEM(rel)
            name = test[len(stem) + 1:] if test.startswith(stem + '_') and not any(
                t['name'] == test for t in new_files.get(rel, [])) else test
            new = next((t for t in new_files.get(rel, []) if t['name'] == name), None)
            olds = old_by_name.get(name, [])
            old = next((t for r, t in olds if r == rel), olds[0][1] if olds else None)
            if new and old:
                sh.classify(new, new_snaps)
                sh.classify(old, old_snaps)
                bits = []
                if norm(new['body']) != norm(old['body']):
                    bits.append('the test body')
                stems = {s for tail in new['snaps'] for s in new_snaps.get(tail, [])}
                changed = sorted(s.split('__')[-1] for s in stems if s in old_bodies and old_bodies[s] != new_bodies.get(s))
                added = sorted(s.split('__')[-1] for s in stems if s not in old_bodies)
                if changed:
                    bits.append('the snapshot%s %s' % ('s' if len(changed) > 1 else '', ', '.join(changed[:3]) + (' and more' if len(changed) > 3 else '')))
                if added:
                    bits.append('a new snapshot %s' % ', '.join(added[:3]))
                if bits:
                    why = 'oracle 0.172 changed ' + ' and '.join(bits)
            elif new and not old:
                why = 'oracle 0.172 renamed or moved the test'
            if why is None and re.search(r'snapshot|not found|ambiguous', text):
                why = 'oracle 0.172 changed the snapshot files this test names'
            if why:
                edits.setdefault(shard, []).append((test, owner, '%s; the port fails: %s' % (why, first[:150].replace('"', "'"))))
                continue
        unexplained.append((shard, test, first))
    for shard, rows in sorted(edits.items()):
        path = os.path.join(CRATE, 'tests/oracle/%s.rs' % shard)
        lines = open(path, encoding='utf-8').read().split('\n')
        for test, owner, reason in rows:
            for i, ln in enumerate(lines):
                if re.match(r'(async )?fn %s\(' % re.escape(test), ln):
                    lines[i + 1:i + 1] = ['    kit::pending(', '        kit::Owner::%s,' % sync.OWNER_ENUM[owner],
                                          '        "%s",' % reason.replace('\\', '\\\\'), '    );']
                    break
            print('PEND %s::%s  %s' % (shard, test, reason[:140]))
        if apply:
            open(path, 'w', encoding='utf-8').write('\n'.join(lines))
    for shard, test, first in unexplained:
        print('UNEXPLAINED %s::%s  %s' % (shard, test, first[:200]))
    print('%d pended%s, %d unexplained' % (sum(len(r) for r in edits.values()), '' if apply else ' (dry run)', len(unexplained)))
    return 1 if unexplained else 0


if __name__ == '__main__':
    args = [a for a in sys.argv[1:] if not a.startswith('--')]
    if len(args) != 1:
        sys.exit(__doc__)
    sys.exit(main(args[0], '--apply' in sys.argv))
