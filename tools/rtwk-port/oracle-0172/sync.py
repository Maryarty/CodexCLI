#!/usr/bin/env python3
"""Carries the oracle shards (tests/oracle/*.rs) from the oracle 0.170 to the oracle in ../tui (0.172).

    python3 -I tools/rtwk-port/oracle-0172/sync.py            # rewrites the shard files and the shard table
    python3 -I tools/rtwk-port/oracle-0172/sync.py --check    # fails when a shard file is not in step

What it does, over the shard files that exist (never a re-cut of the shards):
  * the manifest line of a test that moved (`// ORACLE <file>:<line> <fn>`) gets the file and the line of
    the oracle now (a fn name the new tree has once is found wherever the test went);
  * RENAMES: the four tests 0.172 renamed keep their shard test (manifest line and `fn` renamed);
    RENAME_PENDING names the one whose behaviour changed with its name (a marker goes first in the body);
  * every test of the shards' scope that no manifest names is a new test: a stub
    `kit::pending(Owner, "oracle 0.172 (new test, ...): <cause>")` is inserted after the last test of
    its oracle file in the shard (a new `// ---- oracle:` section at the end when the file is new there);
  * the section headers are rewritten for the files the tests are in now, with the counts of the plan;
  * `docs/rtwk-port/test-shards.md` is rewritten by shards.py (the assignment is the manifests).
A second run changes nothing. The causes of the new tests are the CAUSES table below, by oracle file.
"""
import contextlib
import importlib.util
import io
import os
import re
import subprocess
import sys
import tarfile
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
CRATE = os.path.join(REPO, 'codex-rs', 'tui-rtwk')
spec = importlib.util.spec_from_file_location('shards', os.path.join(CRATE, 'tests/oracle/tools/shards.py'))
sh = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sh)

OLD_REF = '29eb79e9866b3262a777fdf8195c1b9e63684c91'   # the oracle of 0.170 (docs/rtwk-port/ORACLE_REF before the re-pin)
PREFIX = 'oracle 0.172 (new test, the re-pin carries no feature work): '
PREFIX_SNAP = 'oracle 0.172 (the oracle test asserts a snapshot now, the re-pin carries no feature work): '
PREFIX_DROPPED = ('oracle test of 0.170 that banner-fallback (41472b5ac) dropped from this shard with its manifest line; '
                  'restored by the 0.172 re-pin as a stub, not ported: ')

RENAMES = {   # (file in 0.170, name in 0.170) -> (file in 0.172, name in 0.172)
    ('bottom_pane/chat_composer/agents_navigation_tests.rs', 'left_respects_editor_and_vim_history_remaps'):
        ('bottom_pane/chat_composer/agents_navigation_tests.rs', 'left_respects_editor_and_edit_history_remaps'),
    ('chatwidget/tests/composer_submission.rs', 'startup_draft_handoff_preserves_literal_and_shell_bang'):
        ('chatwidget/tests/composer_submission.rs', 'draft_handoffs_preserve_literal_and_shell_bang'),
    ('chatwidget/tests/popups_and_settings.rs', 'experimental_features_toggle_saves_on_exit'):
        ('chatwidget/tests/popups_and_settings.rs', 'experimental_features_cancel_discards_toggle'),
    ('bottom_pane/footer/footer_content_tests.rs', 'prepared_tree_uses_its_natural_width_and_paints_only_the_footer_viewport'):
        ('bottom_pane/status_line_tests.rs', 'prepared_tree_paints_only_the_footer_viewport'),
}
RENAME_PENDING = {
    'experimental_features_cancel_discards_toggle':
        'oracle 0.172 changed the behaviour with the name: a remapped cancel on the experimental features view '
        'closes it and discards the toggle (0.170 saved it on exit and sent SaveExperimentalFeatures); the port '
        'keeps the saving behaviour of 0.170',
}

CAUSES = {   # oracle file -> what 0.172 added there (the cause of the stubs of that file)
    'app/owned_transcript_input_tests.rs':
        "the owned transcript's selection mode takes the markdown-copy chord and a remapped find key",
    'app/owned_transcript_tests.rs':
        "app frames of the owned transcript: the clickable foreground follows mouse motion, the shortcut list and the "
        "80x24 shortcut keyboard fit beside it, the redraw after a terminal shrink that sends no resize event",
    'bottom_pane/async_questions/state_tests.rs':
        "async questions: a horizontally clipped or oversized choice cannot be submitted before every line was shown, "
        "paging waits for the displayed choice, another question's answer keeps the displayed choice",
    'bottom_pane/chat_composer/edit_history_tests.rs':
        "the ordinary composer has undo and redo over grouped typing and paste (0.170 had it for the vim modes only)",
    'bottom_pane/chat_composer/reconnect_tests.rs':
        "the composer after a disconnect: an edit invalidates the ordinary redo, an unavailable thread accepts the "
        "highlighted recovery completion",
    'bottom_pane/chat_composer/slash_argument_tests.rs':
        "the slash command argument popup: completion keeps the tail, dismissal, the parent's policy and the restricted "
        "mode are checked before acceptance, a modified Down submits",
    'bottom_pane/chat_composer/status_surface_tests.rs':
        "the status line keeps the caret anchored while typing",
    'bottom_pane/list_selection_view.rs':
        "the automatic number shortcuts of a selection list stop at nine",
    'bottom_pane/mentions_v2/render_tests.rs':
        "the mention popup keeps graphemes whole when a fuzzy match is truncated",
    'bottom_pane/mod.rs':
        "undo of a clipboard image keeps the buffered typing",
    'bottom_pane/shortcut_overlay_tests.rs':
        "the shortcut overlay draws a base keyboard diagram (falls back to the list, adapts to a probed or unknown "
        "terminal palette, keeps the diagram for keys outside the US layout, leaves remapped tab and function keys)",
    'bottom_pane/textarea/mouse_tests.rs':
        "a wheel scroll after an edit starts at the caret and accumulates without painting",
    'chatwidget/statusline_reader_tests.rs':
        "a status-line resource needs exactly one matching JSON text item",
    'chatwidget/tests/backend_banners_tests.rs':
        "backend banners: zero actions keep the guidance and the composer input, dismissal follows the occurrence, the source "
        "model of an occurrence, a turn on another model keeps the hidden occurrence, the displaced switch prompt, an owner "
        "notification completing across an account change, a new turn dismisses only the shown dismissible content",
    'chatwidget/tests/composer_submission.rs':
        "an archived (read-only) thread view keeps the initial prompt and dismisses the search",
    'chatwidget/tests/questions_tests.rs':
        "an archived view collapses the questions and retains the answers",
    'chatwidget/tests/replay_render_tests.rs':
        "replay: a hidden cloud reply keeps only this turn's committed notification",
    'chatwidget/tests/slash_commands.rs':
        "`/rc` with arguments directs the user to the menu",
    'chatwidget/tests/status_surface_command_tests.rs':
        "the built-in status line accepts a second Enter",
    'chatwidget/tests/status_surface_previews.rs':
        "status and title previews when the project root is missing, the status line setup popup hides Create in cloud threads",
    'chatwidget/thread_usage_tests.rs':
        "the pending status card uses the corrected plan for its usage reply",
    'markdown_render/web_links_tests.rs':
        "an empty reader keeps a visible destination for local links",
    'markdown_render_tests.rs':
        "narrow header-only and record tables keep link columns, escaped pipes and local file targets; a POSIX file URI "
        "keeps a literal backslash in its preview target",
    'pager_overlay/transcript_tests.rs':
        "thread links return the navigation to the overlay's owner",
    'startup_draft_tests.rs':
        "a failed new session drains the queued Enter before the draft returns; the new-session composer renders edits "
        "before the thread start finishes",
    'status_indicator_widget.rs':
        "the status indicator adds an ellipsis when its details overflow and schedules clock ticks only for static bidi headers",
    'transcript_view/input_tests.rs':
        "the transcript underlines the full wrapped agent-activity label; workspace file links show the title with a subtle "
        "hover and open the same location",
    'transcript_view/select_mode_tests.rs':
        "select mode: in-cell word motion past escaped pipes, keyboard cell text across wraps, table marks and shift-click anchors",
    'transcript_view/table_copy_tests.rs':
        "copying table cells: drag and triple-click selections, rectangles, escaped literal pipes",
    'transcript_view/text_tests.rs':
        "document link navigation keeps occurrences across wraps; rendered file targets are interactive only in the workspace",
    'transcript_view_tests.rs':
        "the transcript never reuses painted geometry of cached mutable history; collapsing a tool group refills the viewport",
}
OWNER_ENUM = {
    'session-core': 'SessionCore', 'ui-pane': 'UiPane', 'routes-lists': 'RoutesLists', 'dialogs-pane': 'DialogsPane',
    'chat-nav-pane': 'ChatNavPane', 'chat-live': 'ChatLive', 'mouse': 'Mouse', 'reuse-carry': 'ReuseCarry',
    'startup-flow': 'StartupFlow', 'startup-prompts': 'StartupPrompts', 'onboarding': 'Onboarding',
}
HEADER = re.compile(r'^// ---- oracle: (\S+) \(\d+ screen-level tests here; \d+ state tests left to [\w-]+\)$')
MAN = re.compile(r'^// ORACLE (\S+?):(\d+) (\w+) (kind=.*)$')
STEM = lambda rel: os.path.basename(os.path.splitext(rel)[0])


@contextlib.contextmanager
def old_oracle():
    """The oracle of 0.170 (git archive of OLD_REF) in a temporary directory: yields the path of its `src`."""
    with tempfile.TemporaryDirectory() as tmp:
        tar = subprocess.run(['git', '-C', REPO, 'archive', OLD_REF, 'codex-rs/tui/src'], check=True,
                             stdout=subprocess.PIPE).stdout
        tarfile.open(fileobj=io.BytesIO(tar)).extractall(tmp, filter='data')
        yield os.path.join(tmp, 'codex-rs/tui/src')


def old_tests():
    """name -> [(file, kind)] of the tests of the oracle of 0.170."""
    with old_oracle() as root:
        keep = sh.ORACLE
        sh.ORACLE = root
        try:
            files, snaps, _n = sh.scan()
            out = {}
            for rel, tests in files.items():
                for t in tests:
                    sh.classify(t, snaps)
                    out.setdefault(t['name'], []).append((rel, t['kind']))
        finally:
            sh.ORACLE = keep
    return out


def manifest(out):
    """[(index, oracle file, fn name)] of the manifest lines of `out`."""
    return [(i, m.group(1), m.group(3)) for i, ln in enumerate(out) for m in [MAN.match(ln)] if m]


def sync_shard(shard, plan, locate, origin, problems):
    path = os.path.join(CRATE, 'tests/oracle/%s.rs' % shard['id'])
    text = open(path, encoding='utf-8').read()
    out = text.split('\n')
    fns = set(re.findall(r'\bfn (\w+)\(', text))
    # 1. the manifest lines: the file and the line of the oracle now; renamed tests (manifest line and fn)
    renamed = {}
    for i, ln in enumerate(out):
        m = MAN.match(ln)
        if not m:
            continue
        rel, _line, fn, rest = m.groups()
        loc = locate(rel, fn)
        if loc is None:
            problems.append('%s: %s %s: not in the oracle any more' % (shard['id'], rel, fn))
            continue
        nrel, nline, name = loc
        newfn = RENAMES[(rel, fn)][1] if (rel, fn) in RENAMES else fn
        if newfn != fn:
            renamed[fn] = newfn
        out[i] = '// ORACLE %s:%d %s %s' % (nrel, nline, newfn, rest)
    for old, new in renamed.items():
        out = [re.sub(r'\bfn %s\(' % re.escape(old), 'fn %s(' % new, ln) for ln in out]
    # 2. a renamed test whose behaviour changed with its name: the marker goes first in its body
    for i, _rel, fn in manifest(out):
        if fn in RENAME_PENDING:
            j = i
            while not out[j].startswith('fn '):
                j += 1
            if 'kit::pending(' not in '\n'.join(out[j:j + 3]):
                owner = OWNER_ENUM[re.search(r'owner=([\w-]+)', out[i]).group(1)]
                out[j + 1:j + 1] = ['    kit::pending(', '        kit::Owner::%s,' % owner,
                                    '        "%s",' % RENAME_PENDING[fn], '    );']
                break
    # 3. the new tests: a stub after the last test of their oracle file in the shard
    named = {(rel, fn) for _i, rel, fn in manifest(out)}
    taken, add = set(), {}
    for rel, _screen, owner, tests, _logic in shard['pieces']:
        for t in tests:
            if (rel, t['name']) in named or (rel, '%s_%s' % (STEM(rel), t['name'])) in named:
                continue
            if rel not in CAUSES:
                problems.append('%s: no cause for the new tests of %s' % (shard['id'], rel))
                continue
            name = t['name']
            if name in fns or name in taken:
                name = '%s_%s' % (STEM(rel), name)
            while name in fns or name in taken:
                name += '_'
            taken.add(name)
            refs = []
            for tail in t['snaps']:
                r = sh.snap_ref(tail, plan['snaps'][tail])
                refs.append('snap=%s' % (r if r else '%s(several:%s)' % (tail, '|'.join(plan['snaps'][tail]))))
            man = ('// ORACLE %s:%d %s kind=%s owner=%s %s' % (rel, t['line'], name, t['kind'], owner, ' '.join(refs))).rstrip()
            add.setdefault(rel, []).append([
                man, '#[test]', 'fn %s() {' % name, '    kit::pending(', '        kit::Owner::%s,' % OWNER_ENUM[owner],
                '        "%s",' % (origin(rel, t['name']) + CAUSES[rel]), '    );', '}'])
    for rel, blocks in add.items():
        lines = []
        for blk in blocks:
            lines += [''] + blk
        last = [i for i, r, _f in manifest(out) if r == rel]
        if last:
            j = last[-1]
            while out[j] != '}':
                j += 1
            out[j + 1:j + 1] = lines
        else:
            while out and out[-1] == '':
                out.pop()
            out += lines + ['']
    # 4. the headers: one before the first test of every run of tests of one oracle file, the counts of the plan
    counts = {rel: (len(tests), logic, owner) for rel, _s, owner, tests, logic in shard['pieces']}
    def header(rel):
        n, logic, owner = counts.get(rel, (0, 0, ''))
        return '// ---- oracle: %s (%d screen-level tests here; %d state tests left to %s)' % (rel, n, logic, owner)
    starts = {i: rel for i, rel, _f in manifest(out)}
    res, cur = [], None
    for i, ln in enumerate(out):
        if HEADER.match(ln):
            after = [s for s in sorted(starts) if s > i]
            res.append(header(starts[after[0]]) if after else ln)
            cur = starts[after[0]] if after else cur
            continue
        if i in starts and starts[i] != cur:
            res.append(header(starts[i]))
            cur = starts[i]
        res.append(ln)
    return path, '\n'.join(res)


def main(check):
    sh.RENAMED = dict(RENAMES)
    plan = {}
    sh.main(False, plan)
    files = plan['files']
    byname = {}
    for rel, tests in files.items():
        for t in tests:
            byname.setdefault(t['name'], []).append((rel, t['line']))
    where = {(rel, t['name']): t['line'] for rel, tests in files.items() for t in tests}

    def locate(rel, fn):
        """(file, line, name) of the oracle test a manifest line names, in the oracle now (None: gone)."""
        if (rel, fn) in RENAMES:
            nrel, nname = RENAMES[(rel, fn)]
            return nrel, where[(nrel, nname)], nname
        for name in (fn, fn[len(STEM(rel)) + 1:] if fn.startswith(STEM(rel) + '_') else None):
            if name and (rel, name) in where:
                return rel, where[(rel, name)], name
            if name and len(byname.get(name, ())) == 1:
                nrel, line = byname[name][0]
                return nrel, line, name
        return None

    old = old_tests()

    def origin(rel, name):
        """The prefix of a stub's reason: a test 0.170 did not have, one that asserts a snapshot only now, one the
        0.170 shards lost."""
        hits = old.get(name, [])
        if not hits:
            return PREFIX
        kind = ([k for r, k in hits if r == rel] or [hits[0][1]])[0]
        return PREFIX_SNAP if kind == 'logic' else PREFIX_DROPPED

    problems, results = [], {}
    for shard in plan['shards']:
        path, text = sync_shard(shard, plan, locate, origin, problems)
        results[path] = text
    print('\n'.join(problems))
    stale = [p for p, t in results.items() if open(p, encoding='utf-8').read() != t]
    if check:
        for p in stale:
            print('stale: %s' % os.path.relpath(p, REPO))
        return 1 if stale or problems else 0
    for p in stale:
        open(p, 'w', encoding='utf-8').write(results[p])
    print('%d shard files rewritten' % len(stale))
    sh.main(False)
    return 1 if problems else 0


if __name__ == '__main__':
    sys.exit(main('--check' in sys.argv[1:]))
