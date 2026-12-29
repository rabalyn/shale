#!/usr/bin/env bash
# Shale's UI test environment (DEV-084 .. DEV-087, #884): runs the host-built `shale` binary in a podman container that can reach
# nothing but our test stacks, with a fresh profile on every run. For the runner of the UI tests (#885) and docs/screenshots/regen.sh.
#
#   ui-env.sh net up|down|status    the internal podman network `shale-ui-net` (no route out, no gateway on the host)
#   ui-env.sh image                 build the image (tests/ui-env/Containerfile) when it is not there yet
#   ui-env.sh attach <stack>...     connect running test stacks to the network under their host names (mail caldav forgejo)
#   ui-env.sh run [options] -- <shale arguments>
#       --stacks "mail caldav"   attach these (running) stacks first; their CA certificates appear under /certs/<stack>/ca.crt
#       --vault DIR              mount DIR read-write at /vault
#       --out DIR                mount DIR read-write at /out
#       --mount SRC:DST[:ro]     one more mount (never the home folder, a dot folder of it, or a system folder)
#       --env NAME=VALUE         one more environment variable; `SHALE_UI_NO_GIT=1` is no variable: it runs on a computer without git
#                                (an empty file that cannot be run is mounted over /usr/bin/git and /usr/bin/git-lfs, DEV-108)
#       --profile DIR            keep the profile (HOME and the XDG folders) in DIR on disk instead of the 1 GB memory disk (DEV-206): DIR
#                                must be empty or hold the marker `.shale-ui-env-profile` of an earlier run with --profile (it is then
#                                reused: accounts and caches stay); never the home folder, a dot folder of it or a system folder
#       --config FILE            put FILE as the settings file (config.toml) of the fresh profile, and tell the run to keep it (DEV-101)
#       --secrets FILE           put the entries of FILE into the pretend keyring of the fresh profile before the program starts
#                                (`application|server|user|value` per line, tests/ui-env/seed-secrets, DEV-222)
#       --name NAME              the container's name (default shale-ui-run-<pid>); only `shale-ui-run-mem-<letters, digits, ->` (the memory harness, DEV-208)
#       --label KEY=VALUE        a label of the container (the memory harness finds its own containers by it); repeatable
#       --stack-project S=PROJECT  attach the copy of stack S that has this compose project (`shale-<S>-mem-<name>`, DEV-208); default: the stack's own project
#       --stack-dir S=DIR        matrix and feeds: the folder of that copy, whose `certs/` hold the CA (DEV-208); default: the stack's own folder
#       --memory SIZE            cap the container's memory at SIZE (a number and m or g: 4g, 8192m) with the same amount of memory plus swap, so there is no swap; only with a
#                                `shale-ui-run-mem-` name (the memory harness, DEV-215); the tmpfs of /tmp (512 MB) and the X server count against it
#       --oom-score-adj N        the container's processes are ended first when memory runs out (0 to 1000, DEV-227); only with a `shale-ui-run-mem-` name
#       --cpuset-cpus LIST       run the container on these processors only (an affinity, `0,2,4,6` or `0-3`: digits, commas and dashes), not a share of processor time; only with a
#                                `shale-ui-run-mem-` name (the memory harness, DEV-218)
#       --shale FILE             the binary (default: $SHALE, else target/release/shale, else target/debug/shale)
#       --no-display             run the command as it is, without the virtual X display (the self-check uses it)
#   ui-env.sh check                 prove the fence and the fresh profile in a throw-away container
#   ui-env.sh stacks                print the names of the stacks that `--stacks` and `attach` know
#   ui-env.sh image-tag             print the tag of the image (builds nothing: `podman image exists` says whether it is there)
#   ui-env.sh down                  remove what this script made (the network, its containers); stacks stay up
#
# Environment: SHALE_UI_ENV_PODMAN (the engine, default podman), SHALE_UI_ENV_DRY_RUN=1 (`run` prints the engine command, one argument per
# line, and starts nothing: for the tests that need no engine).
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../.." && pwd)
engine=${SHALE_UI_ENV_PODMAN:-podman}
NET="shale-ui-net"
# TEST-NET-2 (RFC 5737): addresses nobody on the internet has. Shale loads pictures and videos of posts only from public addresses
# (SEC-050), and a private subnet, podman's default, would refuse every picture of the feeds stack (DEV-179)
SUBNET="198.51.100.0/24"
PROBE="shale-ui-probe"
PROBE_IMAGE=docker.io/library/alpine:3.24.2
dry=${SHALE_UI_ENV_DRY_RUN:-}
PROFILE_MARKER=".shale-ui-env-profile"
profile_dir="" # --profile: a folder on disk for /profile (run_container)
run_name="shale-ui-run-$$" # --name (DEV-208)
labels=()                  # --label
memory_cap=""              # --memory (DEV-215)
cpuset=""                  # --cpuset-cpus (DEV-218)
oom_score=""               # --oom-score-adj (DEV-227)
declare -A proj_override dir_override # --stack-project, --stack-dir (DEV-208)
# the stacks `stack_info` knows (DEV-085, DEV-222)
STACKS="mail caldav forgejo paperless zammad xwiki matrix feeds netbox"

die() { echo "ui-env: $*" >&2; exit 1; }
usage() { sed -n '2,37p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//' >&2; exit 2; }

# the base image for the CPU of the host: the Containerfile pins one per CPU by digest
base_arg() {
    case $(uname -m) in
        aarch64 | arm64) sed -n 's/^ARG BASE_ARM64=//p' "$here/Containerfile" ;;
        *) sed -n 's/^ARG BASE_AMD64=//p' "$here/Containerfile" ;;
    esac
}

# the image's tag is made from the Containerfile, the files it copies and the base, so a change of either builds a new image
image_tag() {
    local sum
    sum=$( (cat "$here/Containerfile" "$here/secret-tool" "$here/seed-secrets"; base_arg) | sha256sum | cut -c1-12)
    echo "localhost/shale-ui-env:$sum"
}

# stack name -> "<compose project> <service of the container that holds the network> <host names...> <ca file>"
# with the project of --stack-project and the CA of --stack-dir instead of the defaults (DEV-208)
stack_info() {
    local info
    info=$(stack_info_default "$1") || return 1
    if [ -n "${proj_override[$1]:-}" ]; then info="${proj_override[$1]} ${info#* }"; fi
    if [ -n "${dir_override[$1]:-}" ]; then info="${info% *} ${dir_override[$1]}/certs/ca.crt"; fi
    echo "$info"
}

# the path of a file of the checkout (relative) or of a copy of a stack (absolute)
abs_of() { case $1 in /*) echo "$1" ;; *) echo "$root/$1" ;; esac; }

stack_info_default() {
    case $1 in
        mail) echo "shale-mail-env oauth dovecot mailpit oauth tests/mail-env/certs/ca.crt" ;;
        caldav) echo "shale-caldav-env radicale radicale tests/caldav-env/certs/ca.crt" ;;
        forgejo) echo "shale-forgejo-env forgejo forgejo tests/forgejo-env/certs/ca.crt" ;;
        # plain http on the stack's own port, no certificate (DEV-222): the programs take http:// for localhost only, see stack_forward
        paperless) echo "shale-paperless-env paperless paperless -" ;;
        zammad) echo "shale-zammad-env zammad-nginx zammad -" ;;
        netbox) echo "shale-netbox-env netbox netbox -" ;;
        xwiki) echo "shale-xwiki-env xwiki xwiki -" ;;
        matrix) echo "shale-matrix-env synapse matrix.shale.test tests/matrix-env/certs/ca.crt" ;;
        # plc.directory and video.bsky.app are fixed in the program's code: on this network they are the stack's stand-in (DEV-181)
        feeds) echo "shale-feeds-env front social.shale.test bsky.shale.test plc.directory video.bsky.app tests/feeds-env/data/certs/ca.crt" ;;
        *) return 1 ;;
    esac
}

# stack name -> the ports of the container's own `localhost` that are forwarded to a host name of the stack, "<port>=<host>:<port>"
# words (DEV-114). The mail stack's OAuth2 provider writes the address it is asked at into its tokens as the issuer and Dovecot asks it
# at http://localhost:18080, and Shale takes plain http:// for `localhost` only: so the program in the fence reaches the provider as
# `localhost:18080` too, through a forwarder inside the container that carries only that port to `oauth:18080`.
stack_forward() {
    case $1 in
        mail) echo "18080=oauth:18080" ;;
        # the same for the stacks that speak plain http (DEV-222): the port the host publishes (18100, 18095, 18190, 18120) is the address of the
        # stack in its own tests and in the recipes of the guide, and the clients take plain http:// for localhost only
        paperless) echo "18100=paperless:8000" ;;
        zammad) echo "18095=zammad:8080" ;;
        netbox) echo "18120=netbox:8080" ;;
        # (the forge names its items with its own plain http address, and a link to them is only offered when the account uses the same, FRG-212)
        forgejo) echo "13000=forgejo:3000" ;;
        xwiki) echo "18190=xwiki:8080" ;;
        *) echo "" ;;
    esac
}

# stack name -> read-only files of the stack that the fence needs at a fixed place, "<path in the checkout>:<path in the container>" words
# (DEV-177). matrix: the sign-in opens a browser and the fence has none, so the stack's pretend browser is `xdg-open`; and the helper of the
# Matrix add-on gets no SSL_CERT_FILE (its environment is cleared), so the stack's CA takes the place of the system's bundle.
stack_files() {
    case $1 in
        matrix) echo "tests/matrix-env/pretend-browser.sh:/usr/local/bin/xdg-open ${dir_override[matrix]:-tests/matrix-env}/certs/ca-bundle.crt:/etc/ssl/certs/ca-certificates.crt" ;;
        *) echo "" ;;
    esac
}

net_subnet() { "$engine" network inspect "$NET" --format '{{range .Subnets}}{{.Subnet}}{{end}}'; }
net_exists() { "$engine" network exists "$NET" 2>/dev/null; }

# the stacks' lock (DEV-034): the network and the attachments are shared state of the machine
lock() {
    # shellcheck disable=SC1091
    . "$root/tests/env-lock.sh"
    shale_env_lock
}

# the lock is only for the changes of the network and the attachments, not for the whole run of a container
unlock() { exec 7>&-; }

net_up() {
    lock
    # a network of an older version of this script has another subnet: made again when nothing is on it
    if net_exists && [ "$(net_subnet)" != "$SUBNET" ]; then
        [ -z "$("$engine" ps -a --filter "network=$NET" --format '{{.Names}}')" ] ||
            die "the network $NET has an old subnet and containers on it: run '$0 net down' when no UI test or recording runs, then again"
        "$engine" network rm "$NET" >/dev/null 7>&-
    fi
    if ! net_exists; then
        "$engine" network create --internal --subnet "$SUBNET" "$NET" >/dev/null 7>&-
        echo "network $NET created (internal: no route out)" >&2
    fi
    unlock
}

net_down() {
    lock
    # the probe and the run containers of this script go; a stack's container is only disconnected, it keeps running
    local c
    for c in $("$engine" ps -a --filter "network=$NET" --format '{{.Names}}' 2>/dev/null); do
        case $c in
            shale-ui-*) "$engine" rm -f -t 0 "$c" >/dev/null 2>&1 || true ;;
            *) "$engine" network disconnect "$NET" "$c" >/dev/null 2>&1 || true ;;
        esac
    done
    if net_exists; then "$engine" network rm "$NET" >/dev/null 7>&-; echo "network $NET removed" >&2; fi
    unlock
}

build_image() {
    local tag
    tag=$(image_tag)
    if ! "$engine" image exists "$tag" 2>/dev/null; then
        echo "building $tag (the base image is pinned by digest; the packages come from the Arch mirrors, once)" >&2
        local log
        log=$(mktemp)
        if ! "$engine" build -q --build-arg "BASE=$(base_arg)" -t "$tag" -f "$here/Containerfile" "$here" >"$log" 2>&1; then
            cat "$log" >&2
            rm -f "$log"
            die "the image could not be built"
        fi
        rm -f "$log"
    fi
}

attach_one() {
    local stack=$1 info project service ca names=() container
    info=$(stack_info "$stack") || die "unknown stack '$stack' (known: $STACKS)"
    read -ra words <<< "$info"
    project=${words[0]}
    service=${words[1]}
    container=$("$engine" ps --filter "label=com.docker.compose.project=$project" --filter "label=com.docker.compose.service=$service" --format '{{.Names}}' | head -n 1)
    [ -n "$container" ] || die "the $stack stack is not running (tests/$stack-env/$stack-env.sh up)"
    local w
    for w in "${words[@]:2}"; do
        case $w in tests/* | -) ;; *) names+=(--alias "$w") ;; esac
    done
    if "$engine" inspect --format '{{json .NetworkSettings.Networks}}' "$container" | grep -q "\"$NET\""; then
        return 0
    fi
    "$engine" network connect "${names[@]}" "$NET" "$container" 7>&-
    echo "$stack attached to $NET (host names: ${names[*]//--alias })" >&2
}

attach() {
    net_up
    local s
    for s in "$@"; do attach_one "$s"; done
}

# a path that must never reach the container: the home folder and what holds the person's accounts and sessions
deny_mount_source() {
    local src=$1 home real
    real=$(realpath -m -- "$src")
    home=$(realpath -m -- "${HOME:-/nonexistent}")
    case $real in
        # a drive the desktop mounted (udisks: /run/media/<user>/<drive>, and what is below it) is a data folder; /run/media and /run/media/<user> stay refused
        /run/media/*/* | /run/media/*/*/*) ;;
        / | /run | /run/* | /var/run | /var/run/* | /dev | /dev/* | /proc | /proc/* | /sys | /sys/* | /etc | /etc/*)
            die "refusing to mount $src: a system folder"
            ;;
    esac
    # the home folder itself, or a folder that holds it
    case $home/ in
        "$real"/*) die "refusing to mount $src: it is, or holds, the home folder" ;;
    esac
    # a dot folder of the home folder: ~/.config, ~/.ssh, ~/.local/share, ~/.mozilla ...
    case $real/ in
        "$home"/.*) die "refusing to mount $src: a dot folder of the home folder (accounts, keys, sessions)" ;;
    esac
}

find_shale() {
    local s=${1:-${SHALE:-}} c
    if [ -z "$s" ]; then
        for c in "$root/target/release/shale" "$root/target/debug/shale"; do
            [ -x "$c" ] && s=$c && break
        done
    fi
    [ -n "$s" ] && [ -x "$s" ] || die "no shale binary (cargo build, or --shale FILE, or SHALE=FILE)"
    realpath -- "$s"
}

# run_container <shale file> <display yes|no> <mount args...> -- <env args...> -- <command...>
# the one place that starts a container: everything about the fence and the profile is here
run_container() {
    local shale=$1 display=$2
    shift 2
    local mounts=() envs=() cmd=() part=m a
    for a in "$@"; do
        if [ "$a" = "--" ] && [ "$part" = m ]; then part=e; continue; fi
        if [ "$a" = "--" ] && [ "$part" = e ]; then part=c; continue; fi
        case $part in m) mounts+=("$a") ;; e) envs+=("$a") ;; c) cmd+=("$a") ;; esac
    done
    # the profile: a memory disk made for the run (default), or the folder of --profile, bind-mounted (DEV-206)
    # shellcheck disable=SC2054 # the commas are in the mount options
    local profile_args=(--tmpfs /profile:rw,mode=0700,size=1g,nosuid,nodev,U)
    if [ -n "$profile_dir" ]; then profile_args=(-v "$profile_dir:/profile:rw"); fi
    local label_args=() l
    for l in "${labels[@]}"; do label_args+=(--label "$l"); done
    # the memory cap (DEV-215): the same amount of memory + swap is no swap at all
    local memory_args=()
    if [ -n "$memory_cap" ]; then memory_args=(--memory "$memory_cap" --memory-swap "$memory_cap"); fi
    # the processors (DEV-218): a cpuset is an affinity of every process of the container, whatever its own `taskset` says
    if [ -n "$cpuset" ]; then memory_args+=(--cpuset-cpus "$cpuset"); fi
    if [ -n "$oom_score" ]; then memory_args+=(--oom-score-adj "$oom_score"); fi
    # shellcheck disable=SC2054 # the commas are in the mount options
    local args=(run --rm --pull=never
        --name "$run_name"
        --network "$NET" --http-proxy=false
        --read-only --cap-drop=all --security-opt no-new-privileges --security-opt label=disable --pids-limit 1024
        --userns=keep-id
        --tmpfs /tmp:rw,mode=1777,size=512m
        "${profile_args[@]}" "${label_args[@]}" "${memory_args[@]}"
        --hostname shale-ui
        -v "$shale:/usr/local/bin/shale:ro"
        -e HOME=/profile/home -e XDG_CONFIG_HOME=/profile/config -e XDG_DATA_HOME=/profile/data
        -e XDG_CACHE_HOME=/profile/cache -e XDG_STATE_HOME=/profile/state -e XDG_RUNTIME_DIR=/profile/run
        -e TMPDIR=/profile/tmp -e TZ=UTC -e USER=shale -e LOGNAME=shale
        "${mounts[@]}" "${envs[@]}")
    # shellcheck disable=SC2016 # expanded by the shell inside the container
    local setup='mkdir -p -m 0700 "$HOME" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME" "$XDG_STATE_HOME" "$XDG_RUNTIME_DIR" "$TMPDIR"; if [ -f /seed/config.toml ]; then mkdir -p -m 0700 "$XDG_CONFIG_HOME/shale" && cp /seed/config.toml "$XDG_CONFIG_HOME/shale/config.toml" && chmod 0600 "$XDG_CONFIG_HOME/shale/config.toml" || exit 125; fi; if [ -f /seed/secrets ]; then /usr/local/bin/seed-secrets /seed/secrets || exit 125; fi; for f in $UI_ENV_FORWARD; do command -v socat >/dev/null 2>&1 || exit 125; socat "TCP-LISTEN:${f%%=*},bind=127.0.0.1,fork,reuseaddr" "TCP:${f#*=}" & done; exec "$@"'
    local inner=("${cmd[@]}")
    if [ "$display" = yes ]; then
        inner=(xvfb-run -a -s "-screen 0 1920x1200x24" "${cmd[@]}")
    fi
    args+=("$(image_tag)" sh -c "$setup" sh "${inner[@]}")
    if [ -n "$dry" ]; then
        printf '%s\n' "$engine" "${args[@]}"
        return 0
    fi
    # exec: a signal for this script (the time limit of scripts/ui-tests.sh) reaches the engine, which passes it on to the container
    exec "$engine" "${args[@]}"
}

# ---- run -------------------------------------------------------------------------------------------------------------------
# The folders of the connection broker that a Shale of an earlier run left in the runtime folder of the profile $1 when it was ended hard. A
# computer starts with an empty runtime folder; here it stays on disk, and the process numbers of a new container are those of the last one,
# so a Shale that names its folder by its number finds the old one (DEV-206).
clear_endpoints() {
    if [ -L "$1/run" ]; then return 0; fi
    rm -rf -- "$1"/run/shale-broker-*
}

# --profile DIR: the folder is made when it is missing (not in a dry run), must be empty or carry the marker of an earlier run, and is
# marked; it passes the same refusals as any mount (deny_mount_source). Sets profile_dir.
use_profile() {
    local dir=$1 real
    deny_mount_source "$dir"
    real=$(realpath -m -- "$dir")
    if [ -e "$real" ] && [ ! -d "$real" ]; then die "run: --profile $dir is not a folder"; fi
    if [ -d "$real" ] && [ -n "$(ls -A -- "$real")" ] && [ ! -f "$real/$PROFILE_MARKER" ]; then
        die "run: --profile $dir is not empty and has no $PROFILE_MARKER: it is not a profile of an earlier run, so it is not used"
    fi
    if [ -z "$dry" ]; then
        mkdir -p -m 0700 -- "$real"
        : > "$real/$PROFILE_MARKER"
        clear_endpoints "$real"
    fi
    profile_dir=$real
}

# --name, --label, --stack-project and --stack-dir (DEV-208): what the memory harness needs to find and to attach its own copies; each refuses what is not ours
use_name() {
    case $1 in
        shale-ui-run-mem-[a-z0-9]*) ;;
        *) die "run: --name $1 must begin with shale-ui-run-mem-" ;;
    esac
    case $1 in *[!a-z0-9-]*) die "run: --name $1 may have lower case letters, digits and - only" ;; esac
    run_name=$1
}

use_label() {
    case $1 in
        [a-z]*=[A-Za-z0-9]*) ;;
        *) die "run: --label $1 is not KEY=VALUE" ;;
    esac
    case $1 in *[!A-Za-z0-9._=-]*) die "run: --label $1 may have letters, digits, . _ - and one = only" ;; esac
    labels+=("$1")
}

# --memory SIZE (DEV-215): a plain size only (a number, then m or g: 4g, 8192m), and only for the memory harness's own containers
use_memory() {
    [[ $1 =~ ^[1-9][0-9]{0,6}[mg]$ ]] || die "run: --memory $1 is not a plain size (a number and m or g: 4g, 8192m)"
    memory_cap=$1
}

# --oom-score-adj N (DEV-227): 0 to 1000 (a container can only be moved towards being ended first), and only for the memory harness's own containers
use_oom_score() {
    [[ $1 =~ ^([0-9]{1,3}|1000)$ ]] || die "run: --oom-score-adj $1 is not a number from 0 to 1000"
    oom_score=$1
}

# --cpuset-cpus LIST (DEV-218): digits, commas and dashes, and only for the memory harness's own containers
use_cpuset() {
    [[ $1 =~ ^[0-9]+([,-][0-9]+)*$ ]] || die "run: --cpuset-cpus $1 is not a list of processors (0,2,4,6 or 0-3)"
    cpuset=$1
}

use_stack_project() {
    local stack=${1%%=*} project=${1#*=}
    stack_info_default "$stack" > /dev/null || die "run: --stack-project: unknown stack '$stack' (known: $STACKS)"
    case $project in
        "shale-$stack-mem-"[a-z0-9]*) ;;
        *) die "run: --stack-project $stack=$project must begin with shale-$stack-mem- (a copy of ours; the normal stacks are never touched)" ;;
    esac
    case $project in *[!a-z0-9-]*) die "run: --stack-project $project may have lower case letters, digits and - only" ;; esac
    proj_override[$stack]=$project
}

use_stack_dir() {
    local stack=${1%%=*} dir=${1#*=}
    case $stack in matrix | feeds) ;; *) die "run: --stack-dir is for matrix and feeds only" ;; esac
    case $dir in /*) ;; *) die "run: --stack-dir $dir must be an absolute folder" ;; esac
    deny_mount_source "$dir"
    dir_override[$stack]=$(realpath -m -- "$dir")
}

do_run() {
    local stacks="" vault="" out="" shale="" config="" secrets="" profile="" display=yes no_git=no mounts=() envs=() s
    while [ $# -gt 0 ]; do
        case $1 in
            --stacks) stacks=${2:?--stacks needs a value}; shift 2 ;;
            --vault) vault=${2:?--vault needs a folder}; shift 2 ;;
            --out) out=${2:?--out needs a folder}; shift 2 ;;
            --mount) mounts+=(-v "${2:?--mount needs SRC:DST}"); shift 2 ;;
            --env)
                case ${2:?--env needs NAME=VALUE} in
                    SHALE_UI_NO_GIT=1) no_git=yes ;;
                    *) envs+=(-e "$2") ;;
                esac
                shift 2
                ;;
            --config) config=${2:?--config needs a file}; shift 2 ;;
            --profile) profile=${2:?--profile needs a folder}; shift 2 ;;
            --secrets) secrets=${2:?--secrets needs a file}; shift 2 ;;
            --name) use_name "${2:?--name needs a name}"; shift 2 ;;
            --label) use_label "${2:?--label needs KEY=VALUE}"; shift 2 ;;
            --memory) use_memory "${2:?--memory needs a size}"; shift 2 ;;
            --oom-score-adj) use_oom_score "${2:?--oom-score-adj needs a number}"; shift 2 ;;
            --cpuset-cpus) use_cpuset "${2:?--cpuset-cpus needs a list}"; shift 2 ;;
            --stack-project) use_stack_project "${2:?--stack-project needs STACK=PROJECT}"; shift 2 ;;
            --stack-dir) use_stack_dir "${2:?--stack-dir needs STACK=DIR}"; shift 2 ;;
            --shale) shale=${2:?--shale needs a file}; shift 2 ;;
            --no-display) display=no; shift ;;
            --) shift; break ;;
            *) die "run: unknown option $1 (the program's own arguments come after --)" ;;
        esac
    done
    [ $# -gt 0 ] || die "run: nothing to run; give the arguments of shale after --"
    case $run_name in shale-ui-run-mem-*) ;; *) [ -z "$memory_cap" ] || die "run: --memory is for the memory harness's containers only (--name shale-ui-run-mem-…)"; [ -z "$cpuset" ] || die "run: --cpuset-cpus is for the memory harness's containers only (--name shale-ui-run-mem-…)"; [ -z "$oom_score" ] || die "run: --oom-score-adj is for the memory harness's containers only (--name shale-ui-run-mem-…)" ;; esac
    # a --mount source is the part before the first colon
    local m i=0
    while [ $i -lt ${#mounts[@]} ]; do
        m=${mounts[$((i + 1))]}
        deny_mount_source "${m%%:*}"
        i=$((i + 2))
    done
    if [ -n "$vault" ]; then deny_mount_source "$vault"; mounts+=(-v "$(realpath -m -- "$vault"):/vault:rw"); fi
    if [ -n "$out" ]; then deny_mount_source "$out"; mounts+=(-v "$(realpath -m -- "$out"):/out:rw"); fi
    if [ -n "$profile" ]; then use_profile "$profile"; fi
    if [ -n "$config" ]; then
        [ -f "$config" ] || die "run: --config $config is not a file"
        deny_mount_source "$config"
        # read-only at a fixed place; run_container copies it into the profile, where the program may change its own copy
        mounts+=(-v "$(realpath -- "$config"):/seed/config.toml:ro")
        envs+=(-e SHALE_KEEP_CONFIG=1)
    fi
    if [ -n "$secrets" ]; then
        [ -f "$secrets" ] || die "run: --secrets $secrets is not a file"
        deny_mount_source "$secrets"
        # read-only at a fixed place; run_container's setup puts the entries into the pretend keyring of the profile (DEV-222)
        mounts+=(-v "$(realpath -- "$secrets"):/seed/secrets:ro")
    fi
    local forward=""
    if [ "$no_git" = yes ]; then
        # the file is there, so the program finds a `git` on PATH, and it cannot be run: "git: not found" (the image has git since #962)
        mounts+=(-v "$here/no-exec:/usr/bin/git:ro" -v "$here/no-exec:/usr/bin/git-lfs:ro")
    fi
    for s in $stacks; do
        stack_info "$s" >/dev/null || die "unknown stack '$s' (known: $STACKS)"
        forward="$forward $(stack_forward "$s")"
        local ca
        ca=$(stack_info "$s" | awk '{print $NF}')
        if [ "$ca" != - ]; then
            [ -n "$dry" ] || [ -f "$(abs_of "$ca")" ] || die "the $s stack has no certificates yet (start it first)"
            mounts+=(-v "$(abs_of "$ca"):/certs/$s/ca.crt:ro")
        fi
        local file
        for file in $(stack_files "$s"); do
            [ -n "$dry" ] || [ -f "$(abs_of "${file%%:*}")" ] || die "the $s stack has no ${file%%:*} yet (start it first)"
            mounts+=(-v "$(abs_of "$file"):ro")
        done
    done
    # shellcheck disable=SC2086 # the words, one space between them
    forward=$(echo $forward)
    [ -z "$forward" ] || envs+=(-e "UI_ENV_FORWARD=$forward")
    if [ "$display" = no ] && [ -z "$shale" ] && [ -z "${SHALE:-}" ]; then
        shale="$here/ui-env.sh" # a command that is not the program: nothing to find
    fi
    shale=$(find_shale "$shale")
    if [ -z "$dry" ]; then
        # shellcheck disable=SC2086 # the names are words
        attach $stacks
        build_image
    fi
    local command=(shale "$@")
    [ "$display" = yes ] || command=("$@")
    run_container "$shale" "$display" "${mounts[@]}" -- "${envs[@]}" -- "${command[@]}"
}

# ---- check -----------------------------------------------------------------------------------------------------------------
# the checks that run inside the container (bash; prints "ok: ..." or "FAIL: ..." per line)
read -r -d '' INSIDE <<'EOS' || true
fail=0
ok() { echo "ok: $*"; }
bad() { echo "FAIL: $*"; fail=1; }
reach() { timeout 4 bash -c "exec 3<>/dev/tcp/$1/$2" 2>/dev/null; }
if reach probe 8080; then ok "the stack container 'probe' on the network is reachable by name"; else bad "the stack container 'probe' is not reachable"; fi
if reach 1.1.1.1 443; then bad "1.1.1.1:443 (a public host) is reachable"; else ok "1.1.1.1:443 (a public host) is not reachable"; fi
if reach 8.8.8.8 53; then bad "8.8.8.8:53 is reachable"; else ok "8.8.8.8:53 is not reachable"; fi
if getent hosts example.com >/dev/null 2>&1; then bad "example.com resolves"; else ok "example.com does not resolve"; fi
if awk 'NR > 1 && $2 == "00000000" { found = 1 } END { exit !found }' /proc/net/route; then bad "the container has a default route"; else ok "the container has no default route"; fi
echo "HOME=$HOME"
echo "XDG_CONFIG_HOME=$XDG_CONFIG_HOME XDG_DATA_HOME=$XDG_DATA_HOME XDG_CACHE_HOME=$XDG_CACHE_HOME XDG_RUNTIME_DIR=$XDG_RUNTIME_DIR"
if [ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ] || [ -n "${WAYLAND_DISPLAY:-}" ] || [ -n "${SSH_AUTH_SOCK:-}" ] || [ -n "${DISPLAY:-}" ]; then bad "a session variable of the host is set"; else ok "no D-Bus, Wayland, X or ssh-agent variable of the host"; fi
if [ -n "$(find /run -maxdepth 4 \( -type s -o -path "/run/user/*" \) 2>/dev/null | head -n 1)" ] || [ -e /var/run/docker.sock ] || [ -e /run/podman ]; then bad "a host session socket or user folder is visible"; else ok "no session bus, user folder or container socket is visible"; fi
n=$(find "$HOME" -mindepth 1 2>/dev/null | wc -l)
if [ "$n" = 0 ]; then ok "the profile is empty at the start"; else bad "the profile holds $n entries at the start"; fi
[ "$fail" = 0 ]
EOS

do_check() {
    local shale="" out rc=0 host_home
    net_up
    build_image
    # a stack container on the network: a listening port under the name `probe`
    "$engine" rm -f -t 0 "$PROBE" >/dev/null 2>&1 || true
    "$engine" run -d --rm --name "$PROBE" --network "$NET" --network-alias probe --pull=never "$PROBE_IMAGE" \
        nc -ll -p 8080 -e /bin/true >/dev/null 7>&-
    sleep 1
    out=$(run_container "$here/ui-env.sh" no -- -- bash -c "$INSIDE" 2>&1) || rc=$?
    "$engine" rm -f -t 0 "$PROBE" >/dev/null 2>&1 || true
    printf '%s\n' "$out"
    host_home=$(realpath -m -- "${HOME:-/nonexistent}")
    local inner_home
    inner_home=$(printf '%s\n' "$out" | sed -n 's/^HOME=//p' | head -n 1)
    if [ -z "$inner_home" ] || [ "$inner_home" = "$host_home" ]; then
        echo "FAIL: the HOME inside ($inner_home) is the host user's" >&2
        rc=1
    else
        echo "ok: HOME inside is $inner_home, not the host user's"
    fi
    # the host has no address on the network (a host service that listens everywhere cannot be reached through the gateway)
    local subnet
    subnet=$(net_subnet)
    if command -v ip >/dev/null 2>&1 && [ -n "$subnet" ] && ip -4 -o addr | grep -q " ${subnet%.*}\."; then
        echo "FAIL: the host has an address on $subnet" >&2
        rc=1
    else
        echo "ok: the host has no address on $subnet"
    fi
    # the binary, when there is one: does the image's glibc and the libraries satisfy it?
    if shale=$(find_shale "" 2>/dev/null); then
        local missing
        missing=$("$engine" run --rm --pull=never --network none --security-opt label=disable -v "$shale:/usr/local/bin/shale:ro" "$(image_tag)" \
            sh -c 'ldd /usr/local/bin/shale 2>&1 | grep -E "not found|version .GLIBC" || true' 7>&-)
        if [ -n "$missing" ]; then
            echo "FAIL: the binary does not load in the image:" >&2
            printf '%s\n' "$missing" >&2
            rc=1
        else
            echo "ok: $shale loads in the image (glibc and libraries)"
        fi
    else
        echo "(no shale binary built: the glibc check is skipped)"
    fi
    return "$rc"
}

# ---- main ------------------------------------------------------------------------------------------------------------------
verb=${1:-}
[ $# -eq 0 ] || shift
case $verb in
    net)
        case ${1:-} in
            up) net_up ;;
            down) net_down ;;
            status) if net_exists; then "$engine" network inspect "$NET" --format '{{.Name}} internal={{.Internal}} dns={{.DNSEnabled}}'; else echo "$NET: none"; fi ;;
            *) usage ;;
        esac
        ;;
    image) build_image; image_tag ;;
    stacks) echo "$STACKS" ;;
    image-tag) image_tag ;;
    attach) [ $# -gt 0 ] || usage; attach "$@" ;;
    run) do_run "$@" ;;
    check) do_check ;;
    down) net_down ;;
    *) usage ;;
esac
