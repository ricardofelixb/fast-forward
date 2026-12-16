#!/usr/bin/env bash
# Capture the real window under both fixture themes without using the desktop session.
# Give each background job its own process group, including Cargo and its compilers.
set -muo pipefail
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
cd "$(dirname -- "$0")/.." || exit 1

resolution=${FF_SHOT_SIZE:-1280x720}
if [[ ! $resolution =~ ^[1-9][0-9]*x[1-9][0-9]*$ ]]; then
    printf 'shot: invalid FF_SHOT_SIZE: %s\n' "$resolution" >&2
    exit 1
fi
suffix=${FF_SHOT_SIZE:+-$resolution}
scenes=("$@")
if (( $# == 0 )); then
    shopt -s nullglob
    for file in tools/shot/*.scene; do
        file=${file##*/}
        scenes+=("${file%.scene}")
    done
    shopt -u nullglob
fi
if (( ${#scenes[@]} == 0 )); then
    echo 'shot: no scenes found' >&2
    exit 1
fi
clap_fixture_scene() {
    case $1 in
        picker-plugins|picker-presets|picker-folder-presets|track-effects-clap|track-effects-plugin|automation-clap|automation-insert-readout|return-effects) return 0 ;;
        *) return 1 ;;
    esac
}

clap_features=()
for scene in "${scenes[@]}"; do
    if [[ -z $scene || $scene == */* || ! -f tools/shot/$scene.scene ]]; then
        printf 'shot: unknown scene: %s\n' "$scene" >&2
        exit 1
    fi
    if clap_fixture_scene "$scene"; then
        clap_features=(--features ff-cli/test-synth)
    fi
done
for tool in sway swaymsg grim wtype magick; do
    if ! command -v "$tool" >/dev/null; then
        printf 'shot: missing tool: %s\n' "$tool" >&2
        exit 1
    fi
done

ff="$PWD/target/debug/ff"
sandbox="$PWD/target/debug/ff-shot-sandbox"
scratch=
cleanup_groups=()
cleanup() {
    # Keep group IDs across an interrupt, even if a leader has already exited.
    local pid i
    local -a pids=() running=()
    mapfile -t pids < <(jobs -p)
    for pid in "${pids[@]}"; do cleanup_groups+=("-$pid"); done
    if (( ${#cleanup_groups[@]} )); then
        kill -TERM -- "${cleanup_groups[@]}" 2>/dev/null || :
        for ((i=0; i<10; i++)); do
            running=()
            for pid in "${cleanup_groups[@]}"; do
                if kill -0 -- "$pid" 2>/dev/null; then running+=("$pid"); fi
            done
            cleanup_groups=("${running[@]}")
            (( ${#cleanup_groups[@]} )) || break
            run sleep 0.1
        done
        if (( ${#cleanup_groups[@]} )); then
            kill -KILL -- "${cleanup_groups[@]}" 2>/dev/null || :
        fi
        for pid in "${pids[@]}"; do
            wait "$pid" 2>/dev/null || :
        done
        cleanup_groups=()
    fi
    if [[ -n $scratch ]]; then
        run rm -rf -- "$scratch" || return 1
        scratch=
    fi
}
trap 'trap "" HUP INT TERM; cleanup' EXIT

# Keep the terminal with Bash. A foreground job can take Ctrl+C instead,
# causing Bash to skip its enclosing loops without running the INT trap.
run() {
    "$@" < /dev/null &
    wait "$!"
}

CARGO_TARGET_DIR="$PWD/target" run cargo build --locked -p ff-cli -p ff-shot-sandbox "${clap_features[@]}" || exit 1
run mkdir -p target/shots || exit 1

fail() {
    printf 'shot: %s [%s]' "$scene" "$theme" >&2
    if (( line_no )); then
        printf ' %s:%d: %s' "$scene_file" "$line_no" "$line" >&2
    fi
    printf ': %s\n' "$*" >&2
    return 1
}

window_alive() {
    kill -0 "$ff_pid" 2>/dev/null
}

fail_step() {
    if window_alive; then fail "$@"; else fail 'original ff window exited'; fi
}

run_in_window() {
    window_alive || return 1
    "$@" < /dev/null &
    local pid=$!
    # Poll both PIDs: wait -n can miss a step that has already finished.
    while kill -0 "$pid" 2>/dev/null; do
        window_alive || return 1
        run sleep 0.05 || return 1
    done
    wait "$pid"
}

wait_for_focus() {
    local socket="$scratch/run/sway-ipc.$UID.$sway_pid.sock" deadline=$((SECONDS + 10)) remaining
    while remaining=$((deadline - SECONDS)); (( remaining > 0 )) && window_alive; do
        # Sway rejects this no-op unless the original window matches.
        if run_in_window timeout --foreground "${remaining}s" env "${isolated[@]}" \
            swaymsg -q -s "$socket" "[con_id=__focused__ pid=$ff_pid] nop"; then
            return 0
        fi
        run sleep 0.1 || return 1
    done
    return 1
}

send_input() {
    local error=$1
    shift
    wait_for_focus || { fail_step 'Fast Forward window did not receive focus'; return 1; }
    # wtype can exit before the window handles the input it sent.
    run_in_window env "${isolated[@]}" wtype -s 400 "$@" \
        && run_in_window sleep 0.2 || fail_step "$error"
}

press_key() {
    local key=$1 mod
    local -a press=() release=()
    while [[ $key == *+* ]]; do
        mod=${key%%+*}
        case $mod in
            ctrl|shift|alt) ;;
            *) fail 'key press failed'; return 1 ;;
        esac
        press+=(-M "$mod")
        release=(-m "$mod" "${release[@]}")
        key=${key#*+}
    done
    [[ $key =~ ^[a-zA-Z0-9_]+$ ]] || { fail 'key press failed'; return 1; }
    send_input 'key press failed' "${press[@]}" -k "$key" "${release[@]}"
}

move_pointer() {
    local args=$1 fifo="$scratch/pointer"
    if [[ $args != down && $args != up && ! $args =~ ^[0-9]+\ +[0-9]+$ ]]; then
        fail 'use pointer X Y, pointer down or pointer up'
        return 1
    fi
    wait_for_focus || { fail_step 'Fast Forward window did not receive focus'; return 1; }
    if [[ ! -v pointer_fd ]]; then
        run mkfifo "$fifo" && exec {pointer_fd}<>"$fifo" || { fail 'could not open pointer pipe'; return 1; }
        env "${isolated[@]}" "$PWD/target/debug/ff-shot-pointer" "$resolution" < "$fifo" {pointer_fd}>&- &
        pointer_pid=$!
    fi
    kill -0 "$pointer_pid" 2>/dev/null && printf '%s\n' "$args" >&"$pointer_fd" \
        && run_in_window sleep 0.2 || fail_step 'pointer input failed'
}

wait_for_track() {
    local track=$1 deadline=$((SECONDS + 10)) remaining id
    while remaining=$((deadline - SECONDS)); (( remaining > 0 )) && window_alive; do
        # Poll only the read-only list. Track IDs are in its first column.
        if run_in_window timeout --foreground "${remaining}s" "${session[@]}" "$ff" track list \
            > "$scratch/tracks" 2>/dev/null; then
            while read -r id _; do
                [[ $id != "$track" ]] || return 0
            done < "$scratch/tracks"
        fi
        run sleep 0.1 || return 1
    done
    fail_step "track $track did not appear"
}

play_scene() {
    local step action args text
    while IFS= read -r step || [[ -n $step ]]; do
        ((line_no+=1))
        line=$step
        window_alive || { fail 'original ff window exited'; return 1; }
        read -r action args <<< "$line"
        case $action in
            ''|'#'*) ;;
            ff)
                run_in_window "${session[@]}" --scene "$ff" "${line#*ff}" > /dev/null \
                    || { fail_step 'ff command failed'; return 1; }
                ;;
            key)
                press_key "$args" || return 1
                ;;
            pointer)
                move_pointer "$args" || return 1
                ;;
            type)
                text=${line#*type?}
                [[ $text != "$line" && -n $text ]] || { fail 'typing failed'; return 1; }
                send_input 'typing failed' -- "$text" || return 1
                ;;
            wait)
                if [[ $args =~ ^track[[:space:]]+(t[0-9]+)$ ]]; then
                    wait_for_track "${BASH_REMATCH[1]}" || return 1
                elif [[ $args =~ ^([0-9]+([.][0-9]*)?|[.][0-9]+)$ ]]; then
                    run_in_window sleep "$args" || { fail_step 'wait failed'; return 1; }
                else
                    fail 'use wait SECONDS or wait track ID'
                    return 1
                fi
                ;;
            expect) expectations[line_no]=$line ;;
            *) fail 'unknown step'; return 1 ;;
        esac
        window_alive || { fail 'original ff window exited'; return 1; }
    done < "$scene_file" || { fail 'could not read scene'; return 1; }
}

check_colour() {
    local kind=$1 key=$2 required=$3 colour pixels bound=exactly
    [[ $kind != has ]] || bound=minimum
    colour=$(awk -v key="$key" '$1 == key && $2 == "=" { print substr($3, 2, 7); exit }' "$palette")
    if [[ ! $colour =~ ^#[[:xdigit:]]{6}$ ]]; then
        fail "unknown colour: $key"
        return 1
    fi
    if pixels=$(awk -v rgb="${colour^^}" -v kind="$kind" -v required="$required" '
        $3 == rgb { count = $1 + 0; exit }
        END {
            print count + 0
            exit (kind == "has" ? count + 0 < required + 0 : count + 0 != 0)
        }' "$scratch/histogram"); then
        return 0
    fi
    fail "$key $colour: counted $pixels pixels, required $required $bound"
}

check_picture() {
    local image=$1 size kind key minimum extra
    size=$(magick identify -ping -format '%wx%h' "$image") || { fail 'could not read screenshot size'; return 1; }
    [[ $size == "$resolution" ]] || { fail "screenshot is $size, expected $resolution"; return 1; }
    run magick "$image" -alpha off -depth 8 -format %c histogram:info:- > "$scratch/histogram" \
        || { fail 'could not count screenshot colours'; return 1; }
    check_colour has background 1 || return 1
    for line_no in "${!expectations[@]}"; do
        line=${expectations[line_no]}
        read -r _ kind key minimum extra <<< "$line"
        if [[ -z $extra && $key =~ ^[a-z_]+$ ]]; then
            case $kind in
                has)
                    minimum=${minimum:-1}
                    if [[ $minimum =~ ^[0-9]+$ ]]; then
                        check_colour has "$key" "$minimum" || return 1
                        continue
                    fi
                    ;;
                lacks)
                    if [[ -z $minimum ]]; then
                        check_colour lacks "$key" 0 || return 1
                        continue
                    fi
                    ;;
            esac
        fi
        fail 'use expect has COLOUR [PIXELS] or expect lacks COLOUR'
        return 1
    done
}

wait_for_display() {
    local socket deadline=$((SECONDS + 10))
    while (( SECONDS < deadline )) && kill -0 "$sway_pid" 2>/dev/null; do
        for socket in "$scratch/run"/wayland-*; do
            if [[ -S $socket ]]; then
                isolated+=("WAYLAND_DISPLAY=$socket")
                return 0
            fi
        done
        run sleep 0.1 || return 1
    done
    fail 'private Wayland socket did not appear'
}

wait_for_ff() {
    local deadline=$((SECONDS + 10)) remaining
    while remaining=$((deadline - SECONDS)); (( remaining > 0 )) && kill -0 "$ff_pid" 2>/dev/null; do
        if run timeout --foreground "${remaining}s" "${session[@]}" "$ff" status --json > /dev/null 2>&1; then
            return 0
        fi
        run sleep 0.1 || return 1
    done
    fail 'ff status --json did not answer'
}

capture_scene() {
    play_scene || return 1
    line_no=0
    wait_for_focus || { fail_step 'Fast Forward window did not receive focus'; return 1; }
    run_in_window sleep 0.4 || { fail_step 'settle delay failed'; return 1; }
    window_alive || { fail 'original ff window exited'; return 1; }
    run env "${isolated[@]}" grim -o HEADLESS-1 "$image" || { fail 'grim could not capture the window'; return 1; }
    check_picture "$image"
}

quit_window() {
    local i
    run timeout --foreground 2s "${session[@]}" "$ff" quit --force > /dev/null || { fail 'could not quit ff'; return 1; }
    for ((i=0; i<20; i++)); do
        kill -0 "$ff_pid" 2>/dev/null || break
        run sleep 0.1 || return 1
    done
    if kill -0 "$ff_pid" 2>/dev/null || ! wait "$ff_pid"; then
        fail 'ff did not shut down cleanly'
        return 1
    fi
}

run_shot() {
    local scene_file="tools/shot/$scene.scene" palette="tools/shot/$theme.toml"
    local line_no=0 line= sway_pid ff_pid home_dir theme_dir shot_status=0 pointer_fd pointer_pid
    local image="target/shots/$scene-$theme$suffix.png"
    local -a isolated session project=() expectations=()

    # Let mktemp hand off the path before the parent's signal trap cleans up.
    scratch=$(trap '' HUP INT TERM; mktemp -d "${TMPDIR:-/tmp}/ff-shot.XXXXXXXX") \
        || { fail 'could not make private directory'; return 1; }
    [[ $scratch == /* ]] || scratch=$PWD/$scratch
    home_dir="$scratch/home"
    theme_dir="$home_dir/.local/state/omarchy/current/theme"
    run mkdir -m 700 "$scratch/run" && run mkdir -p "$theme_dir" "$home_dir/.config" \
        && run cp -- "$palette" "$theme_dir/colors.toml" || { fail 'could not install fixture theme'; return 1; }
    isolated=(-u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u DISPLAY -u SWAYSOCK -u I3SOCK -u DBUS_SESSION_BUS_ADDRESS
        -u FONTCONFIG_FILE -u FONTCONFIG_PATH -u CLAP_PATH -u FF_TEST_CLAP_SYSTEM_ROOT
        "XDG_RUNTIME_DIR=$scratch/run" "HOME=$home_dir" "XDG_STATE_HOME=$home_dir/.local/state"
        "XDG_CONFIG_HOME=$home_dir/.config" "XDG_CACHE_HOME=$home_dir/.cache" "XDG_DATA_HOME=$home_dir/.local/share")
    if (( ${#clap_features[@]} )); then
        isolated+=("FF_TEST_CLAP_SYSTEM_ROOT=$scratch/clap")
        if clap_fixture_scene "$scene"; then
            run mkdir "$scratch/clap" && run touch "$scratch/clap/fixture-live.clap" \
                || { fail 'could not install CLAP fixture'; return 1; }
        fi
        if [[ $scene == picker-folder-presets ]]; then
            run touch "$scratch/clap/fixture-folder.clap" \
                && run mkdir -p "$scratch/Presets/Factory" \
                && printf 'Warm\nff.fixture.folder\n0.75\n' > "$scratch/Presets/Factory/Warm.ffpreset" \
                && printf 'Soft\nff.fixture.folder\n0.5\n' > "$scratch/Presets/Factory/Soft.ffpreset" \
                || { fail 'could not install folder presets'; return 1; }
        fi
    fi
    # Apply the same write boundary to CLI steps and commands typed into the window.
    run env -C "$scratch" "${isolated[@]}" "$sandbox" "$ff" --version > /dev/null \
        || { fail 'could not run ff with Linux Landlock ABI 3 write restrictions'; return 1; }

    printf '%s\n' 'xwayland disable' "output HEADLESS-1 resolution $resolution" 'default_border none' > "$scratch/sway.conf" \
        || { fail 'could not write sway config'; return 1; }
    env "${isolated[@]}" WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 WLR_HEADLESS_OUTPUTS=1 \
        sway --unsupported-gpu -c "$scratch/sway.conf" > "$scratch/sway.log" 2>&1 &
    sway_pid=$!
    wait_for_display || { run tail -n 20 "$scratch/sway.log" >&2; return 1; }

    # Arrangement scenes build their own track layout. The starter scene exercises untitled startup.
    if [[ $(head -n 1 "$scene_file") != '# start untitled' ]]; then
        run cp -- tools/shot/empty.ffp "$scratch/song.ffp" || { fail 'could not copy empty project'; return 1; }
        project=(song.ffp)
    fi
    session=(env -C "$scratch" "${isolated[@]}" "$sandbox")
    "${session[@]}" "$ff" open "${project[@]}" --no-audio --no-midi < /dev/null > "$scratch/ff.log" 2>&1 &
    ff_pid=$!
    wait_for_ff || { run tail -n 20 "$scratch/ff.log" >&2; return 1; }
    if [[ -f tools/shot/$scene.ffp ]]; then
        run cp -- "tools/shot/$scene.ffp" "$scratch/fixture.ffp" || { fail 'could not copy scene project'; return 1; }
    fi
    if [[ $scene == opening ]]; then
        # Hold the project read until both the input steps and the capture have run.
        run mkfifo "$scratch/Demo.ffp" || { fail 'could not make held-open project'; return 1; }
    fi
    capture_scene || shot_status=1
    line_no=0
    if [[ $scene == opening ]]; then
        run timeout --foreground 2s dd if=tools/shot/empty.ffp of="$scratch/Demo.ffp" status=none \
            || { fail 'could not release held-open project'; return 1; }
    fi
    if [[ -v pointer_fd ]]; then
        exec {pointer_fd}>&-
        wait "$pointer_pid" || { fail 'pointer client failed'; shot_status=1; }
    fi
    if window_alive; then
        quit_window || return 1
    elif (( shot_status == 0 )); then
        fail 'original ff window exited'
        return 1
    fi
    (( shot_status == 0 )) || return 1
    printf '%s\n' "$image"
}

result=0
for scene in "${scenes[@]}"; do
    for theme in dark light; do
        run_shot || result=1
        cleanup || { printf 'shot: %s [%s]: could not remove %s\n' "$scene" "$theme" "$scratch" >&2; exit 1; }
    done
done
exit "$result"
