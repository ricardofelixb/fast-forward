"""Local regression checks. Pass the path to ff, built next to ff-shot-sandbox."""

import json
import os
from pathlib import Path
import pty
import re
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import time


def check_paths(repo, env, ff):
    # Ubuntu 24.04's setpriv cannot configure Landlock. Do not depend on it.
    setpriv = repo / 'bin/setpriv'
    setpriv.write_text('#!/bin/sh\necho "setpriv: unrecognized option --landlock-access" >&2\nexit 1\n')
    setpriv.chmod(0o700)
    original = repo / 'original.ffp'
    outside = repo.parent / 'outside.ffp'
    for project in (original, outside):
        subprocess.run([ff, 'project', 'new', project], env=env, check=True, stdout=subprocess.DEVNULL)
        subprocess.run([ff, '-p', project, 'track', 'add', 'Original'],
                       env=env, check=True, stdout=subprocess.DEVNULL)
    before = original.read_bytes(), outside.read_bytes()
    for steps, rejected in (
        ('ff save original.ffp\nff open original.ffp\n', False),
        ('ff save ../outside.ffp\n', True),
        (f'ff save {outside}\n', True),
        (f'ff -p {outside} track add Screenshot\n', True),
        (f'ff open {outside} --discard\nff track add Screenshot\nff save\n', True),
    ):
        (repo / 'tools/shot/writes.scene').write_text('ff track add Screenshot\n' + steps)
        result = subprocess.run(['bash', 'tools/shot.sh', 'writes'], cwd=repo, env=env,
                                capture_output=True, text=True, timeout=30)
        assert (original.read_bytes(), outside.read_bytes()) == before, steps
        assert result.returncode == int(rejected), result.stderr
        if rejected:
            lines = steps.splitlines()
            failed_line = f'tools/shot/writes.scene:{1 + len(lines)}: {lines[-1]}'
            assert result.stderr.count(failed_line) == 2, result.stderr


def check_arguments(repo, env, ff):
    # Observe the actual track names before each window closes.
    grim = repo / 'bin/grim'
    grim.write_text(f'''#!/usr/bin/env bash
{shlex.quote(str(ff))} track list --json >> tracks.jsonl || exit 1
exec {shlex.quote(shutil.which('grim'))} "$@"
''')
    grim.chmod(0o700)
    scene = repo / 'tools/shot/arguments.scene'
    scene.write_text(r'''ff track add "Lead Synth"
ff track add 'Single words'
ff track add Pad\ One
ff track add "$(touch bad) $HOME * `pwd`"
''' + r'ff track add End\ ' + '\n')
    shot = ['bash', 'tools/shot.sh', 'arguments']
    result = subprocess.run(shot, cwd=repo, env=env, capture_output=True, text=True, timeout=30)
    assert result.returncode == 0, result.stderr
    names = ['Lead Synth', 'Single words', 'Pad One', '$(touch bad) $HOME * `pwd`', 'End ']
    states = (repo / 'tracks.jsonl').read_text().splitlines()
    assert [[track['name'] for track in json.loads(line)['tracks']] for line in states] == [names, names]

    scene.write_text('ff track add "Unclosed\n')
    result = subprocess.run(shot, cwd=repo, env=env, capture_output=True, text=True, timeout=30)
    assert result.returncode == 1, result.stderr
    assert result.stderr.count('tools/shot/arguments.scene:1: ff track add "Unclosed') == 2, result.stderr
    assert not list(repo.parent.glob('ff-shot.*'))


def check_focus(repo, env):
    # Delay the first focus response. Input and capture must wait for a later
    # query to succeed against the real compositor.
    swaymsg = repo / 'bin/swaymsg'
    swaymsg.write_text(f'''#!/usr/bin/env bash
if [[ ! -e $XDG_RUNTIME_DIR/focus-polled ]]; then
    touch "$XDG_RUNTIME_DIR/focus-polled"
    exit 2
fi
{shlex.quote(shutil.which('swaymsg'))} "$@" && touch "$XDG_RUNTIME_DIR/focus-ready"
''')
    swaymsg.chmod(0o700)
    for name in ('wtype', 'grim'):
        tool = repo / 'bin' / name
        tool.write_text(f'''#!/usr/bin/env bash
if [[ ! -e $XDG_RUNTIME_DIR/focus-ready ]]; then
    echo '{name} started before the compositor confirmed focus' >&2
    exit 1
fi
exec {shlex.quote(shutil.which(name))} "$@"
''')
        tool.chmod(0o700)
    result = subprocess.run(['bash', 'tools/shot.sh', 'base', 'keys'], cwd=repo, env=env,
                            capture_output=True, text=True, timeout=35)
    assert result.returncode == 0, result.stderr
    for scene in ('base', 'keys'):
        assert all((repo / f'target/shots/{scene}-{theme}.png').is_file() for theme in ('dark', 'light'))
    assert not list(repo.parent.glob('ff-shot.*'))


def check_input_effect(repo, env, ff):
    # Let wtype report success before delivering the first key to the real window.
    wtype = repo / 'bin/wtype'
    real_wtype = shlex.quote(shutil.which('wtype'))
    wtype.write_text(f'''#!/usr/bin/env bash
if [[ ${{*: -2}} == '-k a' ]]; then
    (sleep 1; exec {real_wtype} "$@") &
    exit 0
fi
exec {real_wtype} "$@"
''')
    grim = repo / 'bin/grim'
    grim.write_text(f'''#!/usr/bin/env bash
{shlex.quote(str(ff))} track list --json >> tracks.jsonl || exit 1
exec {shlex.quote(shutil.which('grim'))} "$@"
''')
    for tool in (wtype, grim):
        tool.chmod(0o700)
    result = subprocess.run(['bash', 'tools/shot.sh', 'keys'], cwd=repo, env=env,
                            capture_output=True, text=True, timeout=40)
    assert result.returncode == 0, result.stderr
    states = (repo / 'tracks.jsonl').read_text().splitlines()
    assert [[(track['id'], track['muted']) for track in json.loads(line)['tracks']]
            for line in states] == [[('t1', False), ('t2', True)]] * 2
    assert not list(repo.parent.glob('ff-shot.*'))


def check_window_exit(repo, env):
    (repo / 'tools/shot/window-exit.scene').write_text(
        'ff quit --force\nwait 1\nff open --no-audio --no-midi\n')
    shot = subprocess.Popen(['bash', 'tools/shot.sh', 'window-exit', 'base'], cwd=repo, env=env,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                            start_new_session=True)
    try:
        out, err = shot.communicate(timeout=12)
    finally:
        if shot.poll() is None:
            shot.terminate()
            shot.communicate(timeout=5)
    assert shot.returncode == 1, err
    for theme in ('dark', 'light'):
        assert re.search(rf'window-exit \[{theme}\] tools/shot/window-exit.scene:'
                         r'(1: ff quit --force|2: wait 1): original ff window exited', err), err
        assert f'target/shots/base-{theme}.png' in out, out
    assert not list(repo.glob('target/shots/window-exit-*.png'))
    assert not list(repo.parent.glob('ff-shot.*'))


def running(pid):
    try:
        return Path(f'/proc/{pid}/stat').read_text().rsplit(')', 1)[1].split()[0] != 'Z'
    except FileNotFoundError:
        return False


def check_interrupt(repo, env, cargo):
    # Stand in for Cargo and a compiler blocked in the build. The compiler
    # ignores TERM so the script must track the group even after Cargo exits.
    cargo.write_text('''#!/usr/bin/env bash
bash -c 'trap "" TERM; echo "$BASHPID" > compiler; exec sleep 60' &
echo "$BASHPID" > cargo-pid
wait
''')
    (repo / 'tools/shot/interrupt.scene').write_text('wait 0\n')
    shot = subprocess.Popen(['bash', 'tools/shot.sh', 'interrupt'], cwd=repo, env=env,
                            start_new_session=True)
    pids = []
    try:
        for _ in range(100):
            time.sleep(0.05)
            try:
                pids = [int((repo / name).read_text()) for name in ('cargo-pid', 'compiler')]
                break
            except (FileNotFoundError, ValueError):
                pass
        assert pids and all(map(running, pids)), 'build did not start'
        shot.terminate()
        status = shot.wait(timeout=5)
        survivors = [pid for pid in pids if running(pid)]
        assert not survivors, f'build processes survived SIGTERM: {survivors}'
        assert status == 143, status
    finally:
        for pid in [shot.pid, *pids]:
            if running(pid):
                os.kill(pid, signal.SIGKILL)
        shot.wait(timeout=5)


def check_window_interrupt(repo, env, stage):
    if stage == 'startup':
        tool = repo / 'bin/mktemp'
        tool.write_text(f'''#!/usr/bin/env bash
path=$({shlex.quote(shutil.which('mktemp'))} "$@") || exit 1
echo "$BASHPID" > startup
sleep 2
printf '%s\\n' "$path"
''')
    elif stage == 'cleanup':
        tool = repo / 'bin/rm'
        tool.write_text(f'''#!/usr/bin/env bash
if [[ ! -e cleanup && ${{*: -1}} == "$TMPDIR"/ff-shot.* ]]; then
    echo "$BASHPID" > cleanup
    sleep 2
fi
exec {shlex.quote(shutil.which('rm'))} "$@"
''')
    else:
        delay = '0.1' if stage == 'display' else '0.4'
        if stage == 'display':
            sway = repo / 'bin/sway'
            sway.write_text(f'''#!/usr/bin/env bash
{shlex.quote(shutil.which('sleep'))} 0.25
exec {shlex.quote(shutil.which('sway'))} "$@"
''')
            sway.chmod(0o700)
        tool = repo / 'bin/sleep'
        tool.write_text(f'''#!/usr/bin/env bash
if [[ $1 == {delay} && ! -e {stage} ]]; then
    echo "$BASHPID" > {stage}
    set -- 60
fi
exec {shlex.quote(shutil.which('sleep'))} "$@"
''')
    tool.chmod(0o700)
    pid, terminal = pty.fork()
    if pid == 0:
        os.chdir(repo)
        os.execvpe('bash', ['bash', 'tools/shot.sh', 'base', 'keys'], env)
    child = None
    status = None
    try:
        for _ in range(200):
            try:
                child = int((repo / stage).read_text())
                break
            except (FileNotFoundError, ValueError):
                time.sleep(0.05)
        assert child and running(child), f'shot did not reach {stage}'
        assert len(list(repo.parent.glob('ff-shot.*'))) == 1
        children = Path(f'/proc/{pid}/task/{pid}/children').read_text().split()
        os.write(terminal, b'\x03')
        for _ in range(100):
            reaped, result = os.waitpid(pid, os.WNOHANG)
            if reaped:
                status = os.waitstatus_to_exitcode(result)
                break
            time.sleep(0.05)
        assert status == 130, f'Ctrl+C during {stage} exited {status}, expected 130'
        assert not any(running(member) for member in children)
        pictures = {path.name for path in repo.glob('target/shots/*.png')}
        assert pictures == ({'base-dark.png'} if stage == 'cleanup' else set()), pictures
        assert not list(repo.parent.glob('ff-shot.*')), f'Ctrl+C during {stage} left scratch behind'
    finally:
        os.close(terminal)
        if status is None:
            if running(pid):
                os.kill(pid, signal.SIGTERM)
            os.waitpid(pid, 0)


def main():
    mode, binary = sys.argv[1:]
    ff = Path(binary).resolve(strict=True)
    tools = Path(__file__).resolve().parents[1]
    with tempfile.TemporaryDirectory(prefix='shot-regression.') as scratch:
        repo = Path(scratch) / 'repo'
        shutil.copytree(tools / 'shot', repo / 'tools/shot', ignore=shutil.ignore_patterns('test.py'))
        shutil.copy2(tools / 'shot.sh', repo / 'tools/shot.sh')
        bin_dir = repo / 'bin'
        bin_dir.mkdir()
        cargo = bin_dir / 'cargo'
        sandbox = ff.with_name('ff-shot-sandbox')
        cargo.write_text(f'''#!/usr/bin/env bash
mkdir -p target/debug && ln -sf {shlex.quote(str(ff))} target/debug/ff &&
    ln -sf {shlex.quote(str(sandbox))} target/debug/ff-shot-sandbox
''')
        cargo.chmod(0o700)
        runtime = repo / 'runtime'
        runtime.mkdir(mode=0o700)
        env = os.environ | {'PATH': f'{bin_dir}:{os.environ["PATH"]}',
                            'XDG_RUNTIME_DIR': str(runtime), 'TMPDIR': scratch}
        if mode == 'paths':
            check_paths(repo, env, ff)
        elif mode == 'arguments':
            check_arguments(repo, env, ff)
        elif mode == 'focus':
            check_focus(repo, env)
        elif mode == 'input-effect':
            check_input_effect(repo, env, ff)
        elif mode == 'window-exit':
            check_window_exit(repo, env)
        elif mode == 'interrupt':
            check_interrupt(repo, env, cargo)
        elif mode in ('startup', 'display', 'settle', 'cleanup'):
            check_window_interrupt(repo, env, mode)
        else:
            raise ValueError(mode)
        print(f'{mode}: passed')


if __name__ == '__main__':
    main()
