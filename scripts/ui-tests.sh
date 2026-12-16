#!/usr/bin/env bash
# The runner of Shale's UI tests (DEV-088 .. DEV-093, #885): runs scenarios of tests/ui/<area>.conf, each in the fence of
# tests/ui-env/ui-env.sh (DEV-084 .. DEV-086), and writes a report with the spec coverage. How to write a scenario: tests/ui/README.md.
#
#   scripts/ui-tests.sh [options] [AREA | NAME | SPEC-ID]...
#       Without a selection every scenario runs; each argument picks more: an area (`mail` = tests/ui/mail.conf), the name of a
#       scenario, or a spec ID (the scenarios whose `spec` names it). An argument that matches nothing is an error (exit 2).
#   Options:
#       --list            print the picked scenarios (area, name, stacks, spec IDs; tab separated, one per line) and run nothing
#       --coverage        print the spec coverage (markdown) of all scenarios and run nothing
#       --repeat N        run each picked scenario N times (to hunt a flake; nothing is ever retried on its own)
#       --shale FILE      the binary (default: $SHALE, else target/release/shale, else target/debug/shale); nothing is built here
#       --out DIR         the report folder (default target/ui-report/); it is emptied first, when it is empty or holds a report
#       --time-limit N    seconds after which a run is stopped and counts as failed (default 120)
#   Exit code: 0 every run passed (or --list, --coverage), 1 a run failed, 2 a usage or scenario error.
#
# The report folder holds junit.xml, report.md, report.html and, per run, <name>.log, <name>.json, <name>.png, <name>.jsonl (the
# event log of a scenario with `events` or `never`, DEV-138) and (on a failure) <name>-failed.png. Needs bash 4, jq, and podman (through ui-env.sh).
#
# Environment (for the tests of this script, which use stand-ins):
#   SHALE_UI_TESTS_UI_ENV         the fence script (default tests/ui-env/ui-env.sh)
#   SHALE_UI_TESTS_STACK_MAIL, SHALE_UI_TESTS_STACK_CALDAV, SHALE_UI_TESTS_STACK_FORGEJO
#                                 the scripts of the test stacks, called with up, reset and down (default tests/<s>-env/<s>-env.sh)
#   SHALE_UI_TESTS_PODMAN         the engine that tells which stacks run already (default $SHALE_UI_ENV_PODMAN, else podman)
#   SHALE_UI_TESTS_DIR            the folder of the scenarios and their fixtures/ (default tests/ui)
#   SHALE_UI_TESTS_SPEC_DIR       the folder of the spec files (default docs/spec)
#   SHALE_UI_TESTS_SERVER_LIMIT   seconds a `server` command of a scenario may run (default 60)
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/.." && pwd)
ui_env=${SHALE_UI_TESTS_UI_ENV:-$root/tests/ui-env/ui-env.sh}
engine=${SHALE_UI_TESTS_PODMAN:-${SHALE_UI_ENV_PODMAN:-podman}}
scenario_dir=${SHALE_UI_TESTS_DIR:-$root/tests/ui}
spec_dir=${SHALE_UI_TESTS_SPEC_DIR:-$root/docs/spec}
STACKS="mail caldav forgejo"
# The commands a scenario's `server` key may prepare (DEV-106), as <stack>:<verb> of the stack script; nothing else is ever run for a window.
SERVER_VERBS="caldav:change-event forgejo:add-key"
SERVER_LIMIT=${SHALE_UI_TESTS_SERVER_LIMIT:-60}
MAX_SERVER_CALLS=20 # the same number as MAX_SERVER_CALLS of src/script_live.rs
FAKE_NOW=2026-11-15T10:00:00

die() { echo "ui-tests: $*" >&2; exit 2; }
usage() { sed -n '2,15p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//' >&2; exit 2; }

# ---- options -----------------------------------------------------------------------------------------------------------------
do_list=no
do_coverage=no
repeat=1
shale=""
out="$root/target/ui-report"
time_limit=120
picks=()
while [ $# -gt 0 ]; do
    case $1 in
        --list) do_list=yes; shift ;;
        --coverage) do_coverage=yes; shift ;;
        --repeat) repeat=${2:-}; shift 2 || usage ;;
        --shale) shale=${2:?--shale needs a file}; shift 2 ;;
        --out) out=${2:?--out needs a folder}; shift 2 ;;
        --time-limit) time_limit=${2:-}; shift 2 || usage ;;
        -h | --help) usage ;;
        --) shift; picks+=("$@"); break ;;
        -*) echo "ui-tests: unknown option $1" >&2; usage ;;
        *) picks+=("$1"); shift ;;
    esac
done
case $repeat in '' | *[!0-9]* | 0) die "--repeat needs a number of 1 or more, got '$repeat'" ;; esac
case $time_limit in '' | *[!0-9]* | 0) die "--time-limit needs a number of seconds of 1 or more, got '$time_limit'" ;; esac

# ---- the spec rows (DEV-093): ID of every `| ID | ...` line of the spec files ---------------------------------------------------
declare -A known_row=() # ID -> 1
declare -A covered=()   # ID -> 1 (a scenario names it)
spec_files=()           # the spec files with rows, by file name
declare -A file_rows=() # file name -> "ID ID ..." in order
shopt -s nullglob
for f in "$spec_dir"/*.md; do
    ids=$(sed -n 's/^| \([A-Z][A-Z]*-[0-9][0-9]*\) |.*/\1/p' "$f" | tr '\n' ' ')
    [ -n "$ids" ] || continue
    spec_files+=("$(basename "$f")")
    file_rows[$(basename "$f")]=$ids
    for id in $ids; do known_row[$id]=1; done
done
shopt -u nullglob

# ---- the scenarios (DEV-088) -------------------------------------------------------------------------------------------------
# one entry per scenario, in the order of the files (by name) and of the sections
S_AREA=() S_NAME=() S_STEPS=() S_VIEW=() S_SIZE=() S_VAULT=() S_ENV=() S_STACKS=() S_SPEC=() S_RESET=() S_CONFIG=() S_SERVER=() S_REMOTE=() S_OAUTH=() S_REVOKED=() S_EVENTS=() S_NEVER=() S_EVCONTENT=()
declare -A seen_name=() # name -> "file:line"
errors=()
err() { errors+=("$1:$2: $3"); }

# the words of a list, one space between them
normalize() { local w=($1); echo "${w[*]}"; }

# The patterns of an `events` or `never` key (DEV-138): patterns separated by ` ; `, each one or more `key=value` words (the key is
# letters, digits and _, the value has no space and no ;, a key once per pattern). Sets $patterns_out to them with one space between
# words and ` ; ` between patterns; or returns 1 with the mistake in $patterns_err.
read_patterns() {
    local val=$1 p w k
    local word_re='^[A-Za-z0-9_]+=[^[:space:];]+$' edge_re='^[[:space:]]*;|;[[:space:]]*$'
    local -a pats words
    local -A seen
    patterns_out="" patterns_err=""
    if [[ -z ${val//[[:space:]]/} ]]; then patterns_err="no pattern"; return 1; fi
    if [[ $val =~ $edge_re ]]; then patterns_err="an empty pattern at the start or end ('$val')"; return 1; fi
    IFS=$'\x01' read -ra pats <<<"${val// ; /$'\x01'}"
    for p in "${pats[@]}"; do
        words=($p)
        if [ ${#words[@]} -eq 0 ]; then patterns_err="an empty pattern between two ;"; return 1; fi
        seen=()
        for w in "${words[@]}"; do
            if [[ ! $w =~ $word_re ]]; then patterns_err="'$w' is not key=value (a value has no space and no ;, patterns are separated by ' ; ')"; return 1; fi
            k=${w%%=*}
            if [ -n "${seen[$k]:-}" ]; then patterns_err="the key '$k' is twice in the pattern '$p'"; return 1; fi
            seen[$k]=1
        done
        patterns_out+="${patterns_out:+ ; }${words[*]}"
    done
}

parse_file() {
    local file=$1 area line n=0 cur=-1 key val i rest
    area=$(basename "$file" .conf)
    local rel="${file#"$root"/}"
    while IFS= read -r line || [ -n "$line" ]; do
        n=$((n + 1))
        line=${line%$'\r'}
        if [[ $line =~ ^[[:space:]]*(#.*)?$ ]]; then continue; fi
        if [[ $line =~ ^\[(.*)\][[:space:]]*$ ]]; then
            local name=${BASH_REMATCH[1]}
            if [[ ! $name =~ ^[A-Za-z0-9-]+$ ]]; then
                err "$rel" "$n" "the scenario name '$name' has other characters than letters, digits and -"
            elif [ -n "${seen_name[$name]:-}" ]; then
                err "$rel" "$n" "the scenario '$name' is already defined at ${seen_name[$name]}"
            else
                seen_name[$name]="$rel:$n"
            fi
            # a section in error is still read, so the mistakes inside it are listed too
            cur=${#S_NAME[@]}
            S_AREA+=("$area") S_NAME+=("$name") S_STEPS+=("") S_VIEW+=("") S_SIZE+=("1360x840") S_VAULT+=("") S_ENV+=("")
            S_STACKS+=("") S_SPEC+=("") S_RESET+=("no") S_CONFIG+=("") S_SERVER+=("") S_REMOTE+=("") S_OAUTH+=("") S_REVOKED+=("no") S_EVENTS+=("") S_NEVER+=("") S_EVCONTENT+=("no")
            S_LINE[$cur]="$rel:$n"
            continue
        fi
        if [[ $line != *=* ]]; then
            err "$rel" "$n" "not a [name] line, a key = value line or a comment: '$line'"
            continue
        fi
        if [ "$cur" -lt 0 ]; then
            err "$rel" "$n" "a key outside a [name] section (or in one that is an error)"
            continue
        fi
        key=${line%%=*}
        val=${line#*=}
        key=${key#"${key%%[![:space:]]*}"}; key=${key%"${key##*[![:space:]]}"}
        val=${val#"${val%%[![:space:]]*}"}; val=${val%"${val##*[![:space:]]}"}
        case $key in
            steps)
                if [ -z "$val" ]; then err "$rel" "$n" "steps is empty"; else S_STEPS[$cur]=$val; fi
                ;;
            view) S_VIEW[$cur]=$val ;;
            size)
                if [[ $val =~ ^[0-9]+x[0-9]+$ ]]; then S_SIZE[$cur]=$val; else err "$rel" "$n" "size '$val' is not WxH (such as 1360x840)"; fi
                ;;
            vault)
                if [[ -z $val || $val == /* || $val == *..* || $val == *\\* ]]; then
                    err "$rel" "$n" "vault '$val' is not a folder below tests/ui/fixtures/"
                elif [ ! -d "$scenario_dir/fixtures/$val" ]; then
                    err "$rel" "$n" "vault '$val': there is no folder tests/ui/fixtures/$val"
                else
                    S_VAULT[$cur]=$val
                fi
                ;;
            config)
                if [[ -z $val || $val == /* || $val == *..* || $val == *\\* ]]; then
                    err "$rel" "$n" "config '$val' is not a file below tests/ui/fixtures/"
                elif [ ! -f "$scenario_dir/fixtures/$val" ]; then
                    err "$rel" "$n" "config '$val': there is no file tests/ui/fixtures/$val"
                else
                    S_CONFIG[$cur]=$val
                fi
                ;;
            remote)
                if [[ -z $val || $val == /* || $val == *..* || $val == *\\* ]]; then
                    err "$rel" "$n" "remote '$val' is not a folder below tests/ui/fixtures/"
                elif [ ! -d "$scenario_dir/fixtures/$val" ]; then
                    err "$rel" "$n" "remote '$val': there is no folder tests/ui/fixtures/$val"
                else
                    S_REMOTE[$cur]=$val
                fi
                ;;
            env)
                local w bad=""
                for w in $val; do [[ $w =~ ^[A-Za-z_][A-Za-z0-9_]*= ]] || bad=$w; done
                if [ -n "$bad" ]; then err "$rel" "$n" "env word '$bad' is not NAME=value"; else S_ENV[$cur]=$val; fi
                ;;
            stacks)
                local s badstack=""
                for s in ${val//,/ }; do case " $STACKS " in *" $s "*) ;; *) badstack=$s ;; esac; done
                if [ -n "$badstack" ]; then err "$rel" "$n" "unknown stack '$badstack' (known: $STACKS)"; else S_STACKS[$cur]=$(normalize "${val//,/ }"); fi
                ;;
            spec)
                local sp badspec=""
                for sp in ${val//,/ }; do [ -n "${known_row[$sp]:-}" ] || badspec=$sp; done
                if [ -n "$badspec" ]; then err "$rel" "$n" "spec ID '$badspec' is no row of docs/spec/"; else S_SPEC[$cur]=$(normalize "${val//,/ }"); fi
                ;;
            server)
                # `server = <name> <stack> <verb> [word…]`: a command of a stack script that a step `server:<name>` asks the runner to run (DEV-106)
                local sname sstack sverb swords sw sbad="" swarr
                read -r sname sstack sverb swords <<<"$val"
                if [[ ! $sname =~ ^[a-z0-9-]{1,40}$ ]]; then
                    err "$rel" "$n" "server name '$sname' is not 1 to 40 lower-case letters, digits and -"
                elif [[ $'\n'${S_SERVER[$cur]} == *$'\n'"$sname "* ]]; then
                    err "$rel" "$n" "server command '$sname' is already prepared in this scenario"
                elif [ -z "$sstack" ] || [ -z "$sverb" ] || [[ " $SERVER_VERBS " != *" $sstack:$sverb "* ]]; then
                    err "$rel" "$n" "server command '${sstack}:${sverb}' is not one the runner has prepared (known: $SERVER_VERBS)"
                else
                    read -ra swarr <<<"$swords"
                    for sw in "${swarr[@]}"; do [[ $sw =~ ^[A-Za-z0-9._:-]+$ ]] || sbad=$sw; done
                    if [ -n "$sbad" ]; then
                        err "$rel" "$n" "server word '$sbad' has other characters than letters, digits and . _ : - (a _ is a space)"
                    else
                        S_SERVER[$cur]+="$sname $sstack $sverb $swords"$'\n'
                    fi
                fi
                ;;
            reset)
                case $val in yes | no) S_RESET[$cur]=$val ;; *) err "$rel" "$n" "reset is yes or no, not '$val'" ;; esac
                ;;
            mail-oauth)
                # "<account id> <user name>": a refresh token of the mail stack's provider for the user, seeded to that account (DEV-115)
                local ow=($val)
                if [ ${#ow[@]} -eq 2 ] && [[ ${ow[0]} =~ ^[A-Za-z0-9_-]+$ && ${ow[1]} =~ ^[A-Za-z0-9._@+-]+$ ]]; then
                    S_OAUTH[$cur]="${ow[0]} ${ow[1]}"
                else
                    err "$rel" "$n" "mail-oauth '$val' is not '<account id> <user name>' (such as mailenv-oauth oauth@shale.test)"
                fi
                ;;
            mail-oauth-revoked)
                case $val in yes | no) S_REVOKED[$cur]=$val ;; *) err "$rel" "$n" "mail-oauth-revoked is yes or no, not '$val'" ;; esac
                ;;
            events | never)
                # patterns that the event log of the run must (`events`, in this order, other events between are fine) or must never
                # (`never`) hold (DEV-138)
                if read_patterns "$val"; then
                    if [ "$key" = events ]; then S_EVENTS[$cur]=$patterns_out; else S_NEVER[$cur]=$patterns_out; fi
                else
                    err "$rel" "$n" "$key: $patterns_err"
                fi
                ;;
            events-content)
                case $val in yes | no) S_EVCONTENT[$cur]=$val ;; *) err "$rel" "$n" "events-content is yes or no, not '$val'" ;; esac
                ;;
            *) err "$rel" "$n" "unknown key '$key'" ;;
        esac
    done <"$file"
}

declare -A S_LINE=()

# a scenario that prepares server commands (DEV-106): their stacks are its stacks, it resets them (it changes their data), and every
# `server:<name>` step of its script has a command prepared under that name
check_server() {
    local i=$1 where=${S_LINE[$1]} line step sname sstack
    local -a steps
    while IFS= read -r line; do
        [ -n "$line" ] || continue
        read -r sname sstack _ <<<"$line"
        case " ${S_STACKS[$i]} " in *" $sstack "*) ;; *) errors+=("$where: the scenario '${S_NAME[$i]}' prepares a $sstack command but does not list $sstack in stacks") ;; esac
    done <<<"${S_SERVER[$i]}"
    [ -z "${S_SERVER[$i]}" ] || [ "${S_RESET[$i]}" = yes ] || errors+=("$where: the scenario '${S_NAME[$i]}' prepares server commands, which change the data of a stack: it needs reset = yes")
    IFS='|' read -ra steps <<<"${S_STEPS[$i]}"
    for step in "${steps[@]}"; do
        [[ $step == server:* ]] || continue
        sname=${step#server:}
        [[ $'\n'${S_SERVER[$i]} == *$'\n'"$sname "* ]] || errors+=("$where: the step 'server:$sname' of the scenario '${S_NAME[$i]}' has no 'server = $sname <stack> <verb> …' key")
    done
}
conf_files=()
shopt -s nullglob
for f in "$scenario_dir"/*.conf; do conf_files+=("$f"); done
shopt -u nullglob
for f in "${conf_files[@]}"; do parse_file "$f"; done
# a scenario without steps or spec (checked once its section has been read)
for ((i = 0; i < ${#S_NAME[@]}; i++)); do
    [ -n "${S_STEPS[$i]}" ] || errors+=("${S_LINE[$i]}: the scenario '${S_NAME[$i]}' has no steps")
    [ -n "${S_SPEC[$i]}" ] || errors+=("${S_LINE[$i]}: the scenario '${S_NAME[$i]}' has no spec (at least one spec ID it covers)")
    # a seeded token comes from the mail stack's provider, and is revoked there
    if [ -n "${S_OAUTH[$i]}" ] && [[ " ${S_STACKS[$i]} " != *" mail "* ]]; then
        errors+=("${S_LINE[$i]}: the scenario '${S_NAME[$i]}' has mail-oauth but not the stack mail")
    fi
    if [ "${S_REVOKED[$i]}" = yes ] && [ -z "${S_OAUTH[$i]}" ]; then
        errors+=("${S_LINE[$i]}: the scenario '${S_NAME[$i]}' has mail-oauth-revoked without mail-oauth")
    fi
    if [ "${S_EVCONTENT[$i]}" = yes ] && [ -z "${S_EVENTS[$i]}${S_NEVER[$i]}" ]; then
        errors+=("${S_LINE[$i]}: the scenario '${S_NAME[$i]}' has events-content without events or never")
    fi
    check_server "$i"
done
if [ ${#errors[@]} -gt 0 ]; then
    printf 'ui-tests: %s\n' "${errors[@]}" >&2
    exit 2
fi
for ((i = 0; i < ${#S_NAME[@]}; i++)); do
    for id in ${S_SPEC[$i]}; do covered[$id]=1; done
done

# ---- the coverage table, as markdown (DEV-093) -------------------------------------------------------------------------------
# prints, per spec file: rows, rows with a scenario, the IDs of the rest. Fields are separated by tabs.
coverage_rows() {
    local f id total hit missing
    for f in "${spec_files[@]}"; do
        total=0 hit=0 missing=""
        for id in ${file_rows[$f]}; do
            total=$((total + 1))
            if [ -n "${covered[$id]:-}" ]; then hit=$((hit + 1)); else missing="$missing $id"; fi
        done
        printf '%s\t%s\t%s\t%s\n' "$f" "$total" "$hit" "${missing# }"
    done
}

coverage_md() {
    echo "## Spec coverage"
    echo
    echo "Every scenario of tests/ui/ counts, whatever was picked for this run."
    echo
    echo "| spec file | rows | with a scenario | rows without a scenario |"
    echo "|---|---|---|---|"
    local f total hit missing
    while IFS=$'\t' read -r f total hit missing; do
        echo "| $f | $total | $hit | ${missing:-none} |"
    done < <(coverage_rows)
}

if [ "$do_coverage" = yes ]; then
    coverage_md
    exit 0
fi

# ---- the selection (DEV-089) -------------------------------------------------------------------------------------------------
picked=()
if [ ${#picks[@]} -eq 0 ]; then
    for ((i = 0; i < ${#S_NAME[@]}; i++)); do picked+=("$i"); done
else
    declare -A is_picked=()
    for p in "${picks[@]}"; do
        found=no
        for ((i = 0; i < ${#S_NAME[@]}; i++)); do
            hit=no
            if [ "${S_AREA[$i]}" = "$p" ] || [ "${S_NAME[$i]}" = "$p" ]; then hit=yes; fi
            case " ${S_SPEC[$i]} " in *" $p "*) hit=yes ;; esac
            if [ "$hit" = yes ]; then found=yes; is_picked[$i]=1; fi
        done
        [ "$found" = yes ] || errors+=("'$p' is no area, scenario or spec ID of a scenario")
    done
    if [ ${#errors[@]} -gt 0 ]; then
        printf 'ui-tests: %s\n' "${errors[@]}" >&2
        exit 2
    fi
    for ((i = 0; i < ${#S_NAME[@]}; i++)); do [ -n "${is_picked[$i]:-}" ] && picked+=("$i"); done
fi

if [ "$do_list" = yes ]; then
    for i in "${picked[@]}"; do
        printf '%s\t%s\t%s\t%s\n' "${S_AREA[$i]}" "${S_NAME[$i]}" "${S_STACKS[$i]:--}" "${S_SPEC[$i]}"
    done
    exit 0
fi

# ---- preparation of the run --------------------------------------------------------------------------------------------------
command -v jq >/dev/null || die "jq is missing (it reads the result files of the runs)"
[ -f "$ui_env" ] || die "the fence script $ui_env is missing"
if [ -z "$shale" ]; then
    shale=${SHALE:-}
    if [ -z "$shale" ]; then
        for c in "$root/target/release/shale" "$root/target/debug/shale"; do
            [ -x "$c" ] && shale=$c && break
        done
    fi
fi
[ -n "$shale" ] && [ -f "$shale" ] || die "no shale binary (build one, or --shale FILE, or SHALE=FILE); this runner builds nothing"
shale=$(realpath -- "$shale")

out=$(realpath -m -- "$out")
if [ -e "$out" ]; then
    [ -d "$out" ] || die "$out is not a folder"
    if [ -n "$(ls -A "$out")" ] && [ ! -f "$out/report.md" ] && [ ! -f "$out/junit.xml" ]; then
        die "$out is not empty and holds no report of this runner: it would not be emptied (pick another --out)"
    fi
    find "$out" -mindepth 1 -delete
fi
mkdir -p "$out"
work=$(mktemp -d)

stack_script() {
    case $1 in
        mail) echo "${SHALE_UI_TESTS_STACK_MAIL:-$root/tests/mail-env/mail-env.sh}" ;;
        caldav) echo "${SHALE_UI_TESTS_STACK_CALDAV:-$root/tests/caldav-env/caldav-env.sh}" ;;
        forgejo) echo "${SHALE_UI_TESTS_STACK_FORGEJO:-$root/tests/forgejo-env/forgejo-env.sh}" ;;
    esac
}

# is the stack running now? (the same compose projects as ui-env.sh attaches)
stack_running() {
    local project
    case $1 in
        mail) project=shale-mail-env ;;
        caldav) project=shale-caldav-env ;;
        forgejo) project=shale-forgejo-env ;;
    esac
    [ -n "$("$engine" ps --filter "label=com.docker.compose.project=$project" --format '{{.Names}}' 2>/dev/null | head -n 1)" ]
}

# ---- the stacks (DEV-090) ----------------------------------------------------------------------------------------------------
declare -A started=() # stacks this runner started (and stops at the end)
declare -A dirty=()   # stacks that an earlier scenario with reset = yes changed
watcher=""            # the process that answers the `server:` steps of the run in progress

cleanup() {
    local rc=$? s
    trap - EXIT
    [ -z "${watcher:-}" ] || { kill "$watcher" 2>/dev/null || true; wait "$watcher" 2>/dev/null || true; }
    for s in $STACKS; do
        if [ -n "${dirty[$s]:-}" ]; then
            # the last scenario that needed it changed its data (DEV-090): back to the seeded data, so no later run starts from it;
            # a stack started here stays down (`reset` is `down -v`), one that ran before is brought up again
            echo "ui-tests: resetting the $s stack" >&2
            if ! bash "$(stack_script "$s")" reset >/dev/null 2>&1; then
                echo "ui-tests: the $s stack did not reset (tests/$s-env/$s-env.sh reset)" >&2
                [ "$rc" -ne 0 ] || rc=1
            elif [ -z "${started[$s]:-}" ] && ! bash "$(stack_script "$s")" up >/dev/null 2>&1; then
                echo "ui-tests: the $s stack did not come up again (tests/$s-env/$s-env.sh up)" >&2
                [ "$rc" -ne 0 ] || rc=1
            fi
        elif [ -n "${started[$s]:-}" ]; then
            echo "ui-tests: stopping the $s stack" >&2
            bash "$(stack_script "$s")" down >/dev/null 2>&1 || echo "ui-tests: the $s stack did not stop (tests/$s-env/$s-env.sh down)" >&2
        fi
    done
    rm -rf "$work"
    exit "$rc"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

start_stack() {
    local s=$1
    echo "ui-tests: starting the $s stack" >&2
    bash "$(stack_script "$s")" up >&2 || { echo "ui-tests: the $s stack did not come up" >&2; exit 1; }
    started[$s]=1
}

needed=""
for i in "${picked[@]}"; do
    for s in ${S_STACKS[$i]}; do case " $needed " in *" $s "*) ;; *) needed="$needed $s" ;; esac; done
done
for s in $STACKS; do
    case " $needed " in *" $s "*) ;; *) continue ;; esac
    if stack_running "$s"; then
        echo "ui-tests: the $s stack is running already, it stays up" >&2
    else
        start_stack "$s"
    fi
done

# the image and the network are made once, here, and not inside the time limit of a run (the first image build takes minutes)
echo "ui-tests: preparing the image and the network of the fence" >&2
bash "$ui_env" image >&2 || { echo "ui-tests: the image of the fence could not be made (tests/ui-env/ui-env.sh image)" >&2; exit 1; }
bash "$ui_env" net up >&2 || { echo "ui-tests: the network of the fence could not be made (tests/ui-env/ui-env.sh net up)" >&2; exit 1; }

# ---- the runs (DEV-090, DEV-091) ---------------------------------------------------------------------------------------------
R_IDX=() R_STEM=() R_LABEL=() R_OK=() R_REASON=() R_STEP=() R_MSG=() R_TIME=() R_FAILPNG=() R_PNG=()
one_line() { tr '\n\t\r' '   ' | tr -d '\000-\010\013\014\016-\037' | sed 's/ *$//' | cut -c1-2000; }

# Answers the `server:` steps of one run (DEV-106). The window in the fence writes `<dir>/<n>.req` holding the name of a command; this
# looks the name up among the `server` keys of the scenario (the lines in $2: `name stack verb word…`), runs that stack-script command
# and writes `<dir>/<n>.done`: `ok`, or `failed (exit N)` and the end of its output. The content of a request is only ever compared with
# those names, never run, echoed or used as a path: the window can make the runner run nothing but what the scenario file prepared, at most
# MAX_SERVER_CALLS times. The answer is made outside the folder (the window could put a symbolic link at the name of a temporary file there)
# and moved into place over whatever is at its name.
serve_requests() {
    local dir=$1 lines=$2 stem=$3 calls=0 req seq name line l sname sstack sverb rc output tmp
    local -a words
    shopt -s nullglob
    tmp="$work/answer-$stem"
    : >>"$out/$stem.server.log"
    while :; do
        for req in "$dir"/*.req; do
            [ -f "$req" ] && [ ! -L "$req" ] || continue
            seq=${req##*/}
            seq=${seq%.req}
            [[ $seq =~ ^[0-9]{1,3}$ ]] || continue
            [ ! -e "$dir/$seq.done" ] || continue
            calls=$((calls + 1))
            name=$(head -c 80 -- "$req" 2>/dev/null | head -n 1 | tr -d '\r')
            rc=0
            output=""
            if [ "$calls" -gt "$MAX_SERVER_CALLS" ]; then
                rc=1 output="more than $MAX_SERVER_CALLS server requests in one run"
            elif [[ ! $name =~ ^[a-z0-9-]{1,40}$ ]]; then
                rc=1 output="the request is no command name"
            else
                line=""
                while IFS= read -r l; do
                    [ "${l%% *}" = "$name" ] && line=$l
                done <<<"$lines"
                if [ -z "$line" ]; then
                    rc=1 output="the scenario prepared no server command '$name'"
                else
                    read -ra words <<<"$line"
                    sname=${words[0]} sstack=${words[1]} sverb=${words[2]}
                    words=("${words[@]:3}")
                    words=("${words[@]//_/ }")
                    echo "== server:$sname ($sstack $sverb ${words[*]})" >>"$out/$stem.server.log"
                    output=$(SHALE_UI_SERVER_DIR="$dir" timeout --kill-after=5 "$SERVER_LIMIT" bash "$(stack_script "$sstack")" "$sverb" "${words[@]}" </dev/null 2>&1) || rc=$?
                    printf '%s\n' "$output" >>"$out/$stem.server.log"
                fi
            fi
            if [ "$rc" -eq 0 ]; then
                echo ok >"$tmp"
            else
                printf 'failed (exit %s)\n%s\n' "$rc" "$(printf '%s\n' "$output" | tail -n 5 | one_line)" >"$tmp"
            fi
            mv -fT -- "$tmp" "$dir/$seq.done"
        done
        sleep 0.1
    done
}

# The check of the event log of a run (DEV-138): `jq` reads the log (DEV-132) and prints nothing when it holds every pattern of
# `expect` in order and none of `never` (patterns as read_patterns made them), else the first thing that is wrong. Only input of
# the log is compared as text: a field is equal to a word when its JSON text is.
read -r -d '' EVENTS_JQ <<'JQ' || true
def vstr: if type == "string" then . else tojson end;
def patterns($t): if $t == "" then [] else ($t | split(" ; ") | map(split(" ") | map(select(. != "") | capture("^(?<k>[^=]+)=(?<v>.+)$") | {(.k): .v}) | add)) end;
def hit($p): . as $e | ($p | to_entries | all(.[]; $e[.key] != null and ($e[.key] | vstr) == .value));
def pat: [to_entries[] | "\(.key)=\(.value)"] | join(" ");
def brief: tojson | .[0:160];
[inputs] as $all
| ($all[0]) as $h | ($all[1:]) as $ev
| patterns($expect) as $want | patterns($never) as $not
| if ($h.format // "") != "shale-events" or $h.version != 1 then "the log is not shale-events version 1"
  else
    (reduce $want[] as $p ({i: 0, miss: null};
        if .miss != null then .
        else ([range(.i; $ev | length)] | map(select($ev[.] | hit($p))) | first) as $at
            | if $at == null then .miss = $p else .i = $at + 1 end
        end)) as $r
    | ([$not[] as $n | $ev[] | select(hit($n)) | {n: $n, e: .}] | first) as $bad
    | if $r.miss != null then "no event matches `\($r.miss | pat)` (after the ones that matched before it; \($ev | length) events, the last: \($ev[-3:] | map(brief) | join(" | ")))"
      elif $bad != null then "an event that must never happen did: `\($bad.n | pat)` matches \($bad.e | brief)"
      else "" end
  end
JQ
# check_events FILE EXPECT NEVER: no output and 0 when the log is as the scenario says; else the reason on stdout and 1
check_events() {
    local file=$1 expect=$2 never=$3 lines bad msg
    [ -s "$file" ] || { echo "the run wrote no event log"; return 1; }
    lines=$(jq -Rn '[inputs | try (fromjson | if type == "object" then "ok" else "bad" end) catch "bad"] | index("bad") // empty' "$file" 2>&1) || { echo "the event log could not be read: $lines"; return 1; }
    if [ -n "$lines" ]; then bad=$((lines + 1)); echo "the event log is not JSON Lines: line $bad of $(basename "$file") is not a JSON object"; return 1; fi
    msg=$(jq -nr --arg expect "$expect" --arg never "$never" "$EVENTS_JQ" "$file" 2>&1) || { echo "the event log could not be checked: $msg"; return 1; }
    [ -z "$msg" ] || { echo "$msg"; return 1; }
}

run_one() {
    local i=$1 run=$2
    local name=${S_NAME[$i]} stem label
    stem=$name
    label=$name
    if [ "$repeat" -gt 1 ]; then stem="$name.r$run"; label="$name#$run"; fi
    local s
    # a stack an earlier scenario changed is made again from its seeded data (reset, then up)
    for s in ${S_STACKS[$i]}; do
        if [ -n "${dirty[$s]:-}" ]; then
            echo "ui-tests: resetting the $s stack" >&2
            bash "$(stack_script "$s")" reset >&2 || { echo "ui-tests: the $s stack did not reset" >&2; exit 1; }
            bash "$(stack_script "$s")" up >&2 || { echo "ui-tests: the $s stack did not come up again" >&2; exit 1; }
            unset "dirty[$s]"
        fi
    done
    local args=(run)
    [ -z "${S_STACKS[$i]}" ] || args+=(--stacks "${S_STACKS[$i]}")
    local vault_arg=()
    if [ -n "${S_VAULT[$i]}" ]; then
        # a fresh copy of the fixture; `dot-git` and `dot-gitignore` become `.git` and `.gitignore` (a repository cannot hold them)
        local vdir="$work/vault-$stem"
        rm -rf "$vdir"
        mkdir -p "$vdir"
        cp -R "$scenario_dir/fixtures/${S_VAULT[$i]}/." "$vdir/"
        [ ! -d "$vdir/dot-git" ] || mv "$vdir/dot-git" "$vdir/.git"
        [ ! -f "$vdir/dot-gitignore" ] || mv "$vdir/dot-gitignore" "$vdir/.gitignore"
        args+=(--vault "$vdir")
        vault_arg=(--vault /vault)
    fi
    # a bare repository as a file remote: a fresh copy of the fixture at /remote (DEV-110)
    if [ -n "${S_REMOTE[$i]}" ]; then
        local rdir="$work/remote-$stem"
        rm -rf "$rdir"
        mkdir -p "$rdir"
        cp -R "$scenario_dir/fixtures/${S_REMOTE[$i]}/." "$rdir/"
        args+=(--mount "$rdir:/remote")
    fi
    # a settings file for the fresh profile: the run keeps it (DEV-101)
    [ -z "${S_CONFIG[$i]}" ] || args+=(--config "$scenario_dir/fixtures/${S_CONFIG[$i]}")
    # a refresh token of the mail stack's provider, handed to the account of the scenario (DEV-115): signed in by the stack at
    # this very moment (a reset or a restart of the provider kills the older ones), then killed at once when the scenario says so.
    # The file is read-only in the container and read by a debug build only (DEV-112); the token is only good on the test stack.
    if [ -n "${S_OAUTH[$i]}" ]; then
        local ow=(${S_OAUTH[$i]}) answer seed="$work/oauth-$stem.json"
        answer=$(bash "$(stack_script mail)" oauth-token "${ow[1]}") || { echo "ui-tests: the mail stack gave no token for ${ow[1]}" >&2; exit 1; }
        printf '%s' "$answer" | jq -ce --arg account "${ow[0]}" '{account: $account, refresh_token: .refresh_token}' >"$seed" 2>/dev/null || { echo "ui-tests: the mail stack's answer holds no refresh token" >&2; exit 1; }
        if [ "${S_REVOKED[$i]}" = yes ]; then
            bash "$(stack_script mail)" revoke >&2 || { echo "ui-tests: the mail stack's provider did not restart" >&2; exit 1; }
        fi
        args+=(--mount "$seed:/seed/mail-oauth.json:ro" --env SHALE_SEED_MAIL_OAUTH=/seed/mail-oauth.json)
    fi
    # a folder for the window's requests to the runner, the only thing of the runner it can write to besides /out (DEV-106)
    local sdir=""
    if [ -n "${S_SERVER[$i]}" ]; then
        sdir="$work/server-$stem"
        rm -rf "$sdir"
        mkdir -p "$sdir"
        args+=(--mount "$sdir:/server" --env SHALE_UI_SERVER_DIR=/server)
    fi
    args+=(--out "$out" --shale "$shale" --env TZ=UTC --env "SHALE_FAKE_NOW=$FAKE_NOW")
    local w
    for w in ${S_ENV[$i]}; do
        val=${w#*=}
        args+=(--env "${w%%=*}=${val//_/ }")
    done
    args+=(-- --screenshot "/out/$stem.png" --result "/out/$stem.json" --size "${S_SIZE[$i]}")
    # a scenario that checks the event log gets one (DEV-138), without content unless it asks for it
    if [ -n "${S_EVENTS[$i]}${S_NEVER[$i]}" ]; then
        args+=(--events "/out/$stem.jsonl")
        [ "${S_EVCONTENT[$i]}" != yes ] || args+=(--events-content)
    fi
    [ -z "${S_VIEW[$i]}" ] || args+=(--view "${S_VIEW[$i]}")
    args+=("${vault_arg[@]}" --keys "${S_STEPS[$i]}")

    echo "== ${S_AREA[$i]}/$label" >&2
    local t0=$EPOCHREALTIME rc=0
    if [ -n "$sdir" ]; then
        serve_requests "$sdir" "${S_SERVER[$i]}" "$stem" &
        watcher=$!
    fi
    timeout --kill-after=10 "$time_limit" bash "$ui_env" "${args[@]}" >"$out/$stem.log" 2>&1 || rc=$?
    local t1=$EPOCHREALTIME
    if [ -n "$watcher" ]; then
        kill "$watcher" 2>/dev/null || true
        wait "$watcher" 2>/dev/null || true
        watcher=""
        rm -rf "$sdir" "$work/answer-$stem"
    fi
    rm -rf "$work/vault-$stem" "$work/remote-$stem"
    [ "${S_RESET[$i]}" != yes ] || for s in ${S_STACKS[$i]}; do dirty[$s]=1; done

    local ok=no reason="" step="" msg="" result="$out/$stem.json" json_ok="" have=no
    if [ -s "$result" ]; then
        if json_ok=$(jq -r '.ok' "$result" 2>/dev/null) && [ -n "$json_ok" ]; then have=yes; fi
    fi
    if [ "$rc" -eq 124 ] || [ "$rc" -eq 137 ]; then
        reason="time limit (${time_limit} s)"
    elif [ "$have" = yes ] && [ "$json_ok" != true ]; then
        step=$(jq -r '[(.steps // [])[] | select(.ok == false)] | last | if . == null then "" else "step \(.index) `\(.step)`" end' "$result" | one_line)
        msg=$(jq -r '.failure // ""' "$result" | one_line)
        reason="${step:+$step failed}${step:+: }${msg:-the result says the run failed}"
    elif [ "$rc" -ne 0 ]; then
        case $rc in
            2) reason="exit code 2: the script does not parse" ;;
            3) reason="exit code 3: a pointer label is not drawn" ;;
            4) reason="exit code 4: a check failed" ;;
            *) reason="exit code $rc (a crash)" ;;
        esac
        [ "$have" = yes ] || reason="$reason, no result file"
    elif [ "$have" != yes ]; then
        reason="no result file"
    else
        ok=yes
    fi
    if [ "$ok" = yes ] && [ -n "${S_EVENTS[$i]}${S_NEVER[$i]}" ]; then
        local why=""
        check_events "$out/$stem.jsonl" "${S_EVENTS[$i]}" "${S_NEVER[$i]}" >"$work/why-$stem" 2>&1 || ok=no
        if [ "$ok" = no ]; then why=$(one_line <"$work/why-$stem"); reason="event log: $why"; fi
        rm -f "$work/why-$stem"
    fi
    local failpng=no png=no
    [ -f "$out/$stem-failed.png" ] && failpng=yes
    [ -f "$out/$stem.png" ] && png=yes
    R_IDX+=("$i") R_STEM+=("$stem") R_LABEL+=("$label") R_OK+=("$ok") R_REASON+=("$reason") R_STEP+=("$step") R_MSG+=("$msg")
    R_TIME+=("$(awk -v a="${t0/[.,]/}" -v b="${t1/[.,]/}" 'BEGIN { printf "%.2f", (b - a) / 1000000 }')")
    R_FAILPNG+=("$failpng") R_PNG+=("$png")
    if [ "$ok" = yes ]; then echo "   passed" >&2; else echo "   FAILED: $reason" >&2; fi
}

for i in "${picked[@]}"; do
    for ((run = 1; run <= repeat; run++)); do run_one "$i" "$run"; done
done

# ---- the report (DEV-092, DEV-093) -------------------------------------------------------------------------------------------
# a cell of a markdown table or a list line: `|` is escaped
md_esc() { local t=${1//|/\\|}; printf '%s' "$t"; }
xml_esc() { printf '%s' "$1" | tr -d '\000-\010\013\014\016-\037' | sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g' -e 's/"/\&quot;/g' -e "s/'/\&#39;/g"; }

total=${#R_IDX[@]}
failed=0
for ok in "${R_OK[@]}"; do [ "$ok" = yes ] || failed=$((failed + 1)); done
passed=$((total - failed))
sum_time=0
for t in "${R_TIME[@]}"; do sum_time=$(awk -v a="$sum_time" -v b="$t" 'BEGIN { printf "%.2f", a + b }'); done

# junit.xml: one testsuite per area, one testcase per run
{
    echo '<?xml version="1.0" encoding="UTF-8"?>'
    echo "<testsuites name=\"shale-ui-tests\" tests=\"$total\" failures=\"$failed\" time=\"$sum_time\">"
    areas=()
    for i in "${picked[@]}"; do case " ${areas[*]:-} " in *" ${S_AREA[$i]} "*) ;; *) areas+=("${S_AREA[$i]}") ;; esac; done
    for a in "${areas[@]}"; do
        n=0 f=0 tt=0
        for ((k = 0; k < total; k++)); do
            [ "${S_AREA[${R_IDX[$k]}]}" = "$a" ] || continue
            n=$((n + 1))
            [ "${R_OK[$k]}" = yes ] || f=$((f + 1))
            tt=$(awk -v x="$tt" -v y="${R_TIME[$k]}" 'BEGIN { printf "%.2f", x + y }')
        done
        echo "  <testsuite name=\"$(xml_esc "$a")\" tests=\"$n\" failures=\"$f\" time=\"$tt\">"
        for ((k = 0; k < total; k++)); do
            [ "${S_AREA[${R_IDX[$k]}]}" = "$a" ] || continue
            echo "    <testcase classname=\"$(xml_esc "$a")\" name=\"$(xml_esc "${R_LABEL[$k]}")\" time=\"${R_TIME[$k]}\">"
            if [ "${R_OK[$k]}" != yes ]; then
                echo "      <failure message=\"$(xml_esc "${R_REASON[$k]}")\" type=\"failure\">$(xml_esc "${R_STEP[$k]:+failed step: ${R_STEP[$k]}; }${R_MSG[$k]:-${R_REASON[$k]}}")</failure>"
            fi
            echo "    </testcase>"
        done
        echo "  </testsuite>"
    done
    echo "</testsuites>"
} >"$out/junit.xml"

# report.md
{
    echo "# UI test report"
    echo
    echo "$total run(s): $passed passed, $failed failed; $sum_time s."
    echo
    echo "| area | scenario | result | seconds | spec |"
    echo "|---|---|---|---|---|"
    for ((k = 0; k < total; k++)); do
        i=${R_IDX[$k]}
        res=passed
        [ "${R_OK[$k]}" = yes ] || res=FAILED
        echo "| $(md_esc "${S_AREA[$i]}") | $(md_esc "${R_LABEL[$k]}") | $res | ${R_TIME[$k]} | $(md_esc "${S_SPEC[$i]}") |"
    done
    if [ "$failed" -gt 0 ]; then
        echo
        echo "## Failures"
        for ((k = 0; k < total; k++)); do
            [ "${R_OK[$k]}" = yes ] && continue
            echo
            echo "### ${S_AREA[${R_IDX[$k]}]} / ${R_LABEL[$k]}"
            echo
            echo "- reason: $(md_esc "${R_REASON[$k]}")"
            [ -z "${R_STEP[$k]}" ] || echo "- failed step: $(md_esc "${R_STEP[$k]}")"
            [ -z "${R_MSG[$k]}" ] || echo "- expected and seen: $(md_esc "${R_MSG[$k]}")"
            [ "${R_FAILPNG[$k]}" != yes ] || echo "- picture: [${R_STEM[$k]}-failed.png](${R_STEM[$k]}-failed.png)"
            echo "- log: [${R_STEM[$k]}.log](${R_STEM[$k]}.log)"
        done
    fi
    echo
    coverage_md
} >"$out/report.md"

# report.html: static, no script, nothing loaded from outside
{
    echo '<!DOCTYPE html>'
    echo '<html lang="en"><head><meta charset="utf-8"><title>UI test report</title>'
    echo '<style>body{font-family:sans-serif;margin:2em}table{border-collapse:collapse}td,th{border:1px solid #888;padding:.25em .6em;text-align:left;vertical-align:top}.fail{color:#a00;font-weight:bold}.pass{color:#060}img{max-width:40em;border:1px solid #888}</style>'
    echo '</head><body>'
    echo '<h1>UI test report</h1>'
    echo "<p>$total run(s): $passed passed, $failed failed; $sum_time s.</p>"
    echo '<table><tr><th>area</th><th>scenario</th><th>result</th><th>seconds</th><th>spec</th><th>log</th></tr>'
    for ((k = 0; k < total; k++)); do
        i=${R_IDX[$k]}
        if [ "${R_OK[$k]}" = yes ]; then cls=pass res=passed; else cls=fail res=FAILED; fi
        echo "<tr><td>$(xml_esc "${S_AREA[$i]}")</td><td>$(xml_esc "${R_LABEL[$k]}")</td><td class=\"$cls\">$res</td><td>${R_TIME[$k]}</td><td>$(xml_esc "${S_SPEC[$i]}")</td><td><a href=\"$(xml_esc "${R_STEM[$k]}").log\">log</a></td></tr>"
    done
    echo '</table>'
    if [ "$failed" -gt 0 ]; then
        echo '<h2>Failures</h2>'
        for ((k = 0; k < total; k++)); do
            [ "${R_OK[$k]}" = yes ] && continue
            echo "<h3>$(xml_esc "${S_AREA[${R_IDX[$k]}]}") / $(xml_esc "${R_LABEL[$k]}")</h3><ul>"
            echo "<li>reason: $(xml_esc "${R_REASON[$k]}")</li>"
            [ -z "${R_STEP[$k]}" ] || echo "<li>failed step: <code>$(xml_esc "${R_STEP[$k]}")</code></li>"
            [ -z "${R_MSG[$k]}" ] || echo "<li>expected and seen: $(xml_esc "${R_MSG[$k]}")</li>"
            echo "<li>log: <a href=\"$(xml_esc "${R_STEM[$k]}").log\">$(xml_esc "${R_STEM[$k]}").log</a></li></ul>"
            [ "${R_FAILPNG[$k]}" != yes ] || echo "<p><img src=\"$(xml_esc "${R_STEM[$k]}")-failed.png\" alt=\"the window when the run failed\"></p>"
        done
    fi
    echo '<h2>Spec coverage</h2>'
    echo '<p>Every scenario of tests/ui/ counts, whatever was picked for this run.</p>'
    echo '<table><tr><th>spec file</th><th>rows</th><th>with a scenario</th><th>rows without a scenario</th></tr>'
    while IFS=$'\t' read -r f t h m; do
        echo "<tr><td>$(xml_esc "$f")</td><td>$t</td><td>$h</td><td>$(xml_esc "${m:-none}")</td></tr>"
    done < <(coverage_rows)
    echo '</table></body></html>'
} >"$out/report.html"

echo "ui-tests: $total run(s), $passed passed, $failed failed; report in $out/report.html" >&2
[ "$failed" -eq 0 ]
