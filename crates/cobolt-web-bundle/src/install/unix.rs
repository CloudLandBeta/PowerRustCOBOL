//! The install script for Linux (systemd) and macOS (launchd): one `bash` file that checks everything
//! before it changes anything, undoes what it did when a step fails, and can be run again to update.

use super::{msg, msg_for, sh_quote, usage_lines, with_slots, Install, TargetOs, KEYS};

pub(super) fn script(i: &Install) -> String {
    let mac = i.os == TargetOs::MacOs;
    let b = i.backend.as_ref();
    let mut s = String::new();

    s.push_str(&format!(
        "#!/usr/bin/env bash\n# {project}: installs the application on this computer (PowerRustCOBOL AI, Package).\n# It writes the web files, the Backend as a {kind}, and an nginx site; it needs this file's package ({zip}) beside it.\n#   sudo bash ./{script} <nginx-folder>\n# Run it again to update: the records in data/, the environment file and the logs are kept.\n",
        project = i.project.replace('\n', " "),
        kind = if mac { "launchd service" } else { "systemd service" },
        zip = i.zip_name(),
        script = i.script_name(),
    ));
    s.push_str("set -u\numask 022\n\n");

    let host = b.map(|b| b.addr.rsplit_once(':').map(|(h, _)| h.trim_matches(|c| c == '[' || c == ']').to_owned()).unwrap_or_else(|| "127.0.0.1".into())).unwrap_or_else(|| "127.0.0.1".into());
    let var = |name: &str, value: &str| format!("{name}={}\n", sh_quote(value));
    s.push_str(&var("PROJECT", &i.project.replace('\n', " ")));
    s.push_str(&var("SLUG", &i.slug));
    s.push_str(&var("SERVICE", &i.service()));
    s.push_str(&var("ACCOUNT", &i.account()));
    s.push_str(&var("ZIP", &i.zip_name()));
    s.push_str(&var("ZIP_SHA256", &i.zip_sha256));
    s.push_str(&var("EXE", b.map(|b| b.exe.as_str()).unwrap_or("")));
    s.push_str(&var("HOST", &host));
    s.push_str(&var("PORT", &b.map(|b| b.port.to_string()).unwrap_or_default()));
    s.push_str(&var("WSS", if i.wss { "1" } else { "0" }));
    s.push_str(&var("HAS_BACKEND", if b.is_some() { "1" } else { "0" }));
    s.push_str(&var("SERVES", i.serves.word()));
    s.push_str(&var("HAS_KB", if b.is_some_and(|b| b.has_kb) { "1" } else { "0" }));
    s.push_str(&var("SERVER_NAME_DEFAULT", &i.server_name));
    s.push_str(&var("PLACEHOLDER", super::SERVER_PLACEHOLDER));
    s.push_str(&var("INSTALL_DEFAULT", &i.default_install_dir()));
    s.push_str(&var("REQUIRED", &b.map(|b| b.required_secrets.join(" ")).unwrap_or_default()));
    s.push_str("STATE_DIR=/etc/$SLUG\nLOG_DIR=/var/log/$SLUG\n");
    s.push_str(&format!("OS={}\n\n", if mac { "macos" } else { "linux" }));

    for key in KEYS {
        s.push_str(&format!("M_{key}={}\n", sh_quote(&with_slots(msg_for(key, i.serves, i.lang), |_| "%s".into()))));
    }
    s.push('\n');

    // The usage text, with the descriptions already in the language.
    let lines = usage_lines(
        i,
        |name| {
            let value = match name {
                "install-dir" => "DIR",
                "server-name" => "NAME",
                "other-server" => "",
                _ => "FILE",
            };
            format!("--{name} {value}")
        },
        "<nginx-folder>",
    );
    s.push_str("usage() {\n  cat <<'PRC_USAGE'\n");
    s.push_str(&format!("{}: sudo bash ./{} <nginx-folder> [options]\n\n", msg("usage", i.lang), i.script_name()));
    for (flag, text) in lines {
        s.push_str(&format!("  {flag:<24} {text}\n"));
    }
    s.push_str("PRC_USAGE\n}\n\n");

    s.push_str(COMMON);
    s.push_str(if mac { MACOS_ACCOUNT } else { LINUX_ACCOUNT });
    s.push_str(if mac { MACOS_SERVICE } else { LINUX_SERVICE });
    s.push_str("\n# The nginx site this installation writes; the script puts the name, the folder and the certificate where the @ marks are.\nwrite_site_template() {\n  cat >\"$WORK/site.tpl\" <<'PRC_SITE'\n");
    s.push_str(&i.site_template());
    s.push_str("PRC_SITE\n}\n");
    s.push_str(ASK);
    s.push_str(MAIN);
    s
}

/// The file a person double-clicks on macOS (spec 118 R5, R9): Terminal opens it, it starts the script beside it (which
/// asks, then asks for the password itself) and keeps the window open until Enter is pressed.
pub(super) fn launcher(i: &Install) -> String {
    format!(
        "#!/bin/bash\n# {project}: double-click this file to install the application (PowerRustCOBOL AI, Package).\n# It runs {script} beside it, which asks a few questions.\ncd \"$(dirname \"$0\")\" || exit 1\nbash ./{quoted}\ncode=$?\nprintf '\\n%s ' {close}\nread -r _\nexit \"$code\"\n",
        project = i.project.replace('\n', " "),
        script = i.script_name(),
        quoted = sh_quote(&i.script_name()),
        close = sh_quote(msg("q_close", i.lang)),
    )
}

const COMMON: &str = r##"err(){ printf '!! %s\n' "$1" >&2; }
say() { printf '==> %s\n' "$1"; }
warn() { printf '!  %s\n' "$1" >&2; }
fmt() { local f=$1; shift; printf "$f" "$@"; }
q() { printf '%q' "$1"; }
abspath() { case $1 in /*) printf '%s' "$1" ;; *) printf '%s/%s' "$(pwd)" "${1#./}" ;; esac; }
tcp_open() { (exec 3<>"/dev/tcp/$1/$2") 2>/dev/null; }
esc_re() { printf '%s' "$1" | sed -e 's/[].[^$*\\/|]/\\&/g'; }
sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1" | awk '{print $1}'
  else openssl dgst -sha256 -r "$1" | awk '{print $1}'; fi
}
die_usage() { err "$1"; usage >&2; exit 2; }

# What this run changed, undone in reverse order when a step fails.
UNDO=()
STEP=''
undo() { UNDO[${#UNDO[@]}]=$1; }
rollback() {
  local n=${#UNDO[@]}
  trap - INT TERM
  [ "$n" -gt 0 ] || return 0
  while [ "$n" -gt 0 ]; do n=$((n - 1)); eval "${UNDO[$n]}" >/dev/null 2>&1; done
  say "$M_s_restored" >&2
}
fail() { err "$1"; rollback; exit 1; }
must() { "$@" || fail "$(fmt "$M_e_failed" "$*")"; }
step() { STEP=$1; say "$1"; }
WORK=''
# The secrets typed in answer to the questions, in a file only this user reads, gone when the script ends.
ENV_TMP=''
cleanup() { [ -z "$WORK" ] || rm -rf "$WORK"; [ -z "$ENV_TMP" ] || rm -f "$ENV_TMP"; }
"##;

/// The questions, asked when the script starts with no parameter from a terminal (spec 118 R6, R7): as the ordinary user,
/// each with its default; then the script starts itself again with `sudo` and the answers as its parameters, so the run
/// that changes the system is exactly an unattended one.
const ASK: &str = r##"
# ---- the questions (no parameter, and a person at a terminal) ----
CHECKED=''
# A path as a person types or drops it: spaces around, quotes around, a space escaped by the Terminal, a leading ~.
clean_path() {
  local p=$1
  p=${p#"${p%%[![:space:]]*}"}; p=${p%"${p##*[![:space:]]}"}
  case $p in \'*\') p=${p#\'}; p=${p%\'} ;; \"*\") p=${p#\"}; p=${p%\"} ;; esac
  p=${p//\\ / }
  case $p in '~') p=$HOME ;; '~/'*) p=$HOME/${p#\~/} ;; esac
  printf '%s' "$p"
}
v_nginx() {
  local p; p=$(clean_path "$1")
  if [ -n "$p" ] && [ -d "$p" ] && { [ -f "$p/nginx.conf" ] || [ -f "$p/conf/nginx.conf" ]; }; then CHECKED=$(cd "$p" && pwd); return 0; fi
  err "$(fmt "$M_e_bad_nginx" "$p")"; return 1
}
v_install() {
  local p; p=$(clean_path "$1"); [ "$p" = / ] || p=${p%/}
  case $p in /*) ;; *) err "$(fmt "$M_e_path" "$p")"; return 1 ;; esac
  case $p in *[!A-Za-z0-9._/+-]*) err "$(fmt "$M_e_path" "$p")"; return 1 ;; esac
  CHECKED=$p
}
v_server() {
  case $1 in *[!A-Za-z0-9._*\ -]*|'') err "$(fmt "$M_e_name" "$1")"; return 1 ;; esac
  if [ "$HAS_BACKEND" = 1 ]; then
    case ${1%% *} in _|*'*'*) err "$(fmt "$M_e_host" "${1%% *}")"; return 1 ;; esac
  fi
  CHECKED=$1
}
lower() { printf '%s' "$1" | tr 'ABCDEFGHIJKLMNOPQRSTUVWXYZ' 'abcdefghijklmnopqrstuvwxyz'; }
# A phone's application carries the server it was built to call (spec 127): is it one of these names?
calls_this() {
  local n names want
  [ "$SERVES" = mobile ] && [ -n "$SERVER_NAME_DEFAULT" ] || return 0
  want=$(lower "$SERVER_NAME_DEFAULT")
  read -ra names <<<"$(lower "$1")"
  for n in "${names[@]}"; do
    # shellcheck disable=SC2254 # a name of nginx may be *.example.com
    case $want in $n) return 0 ;; esac
  done
  return 1
}
v_file() {
  local p; p=$(clean_path "$1")
  [ -n "$p" ] && p=$(abspath "$p")
  if [ -z "$p" ] || [ ! -f "$p" ]; then err "$(fmt "$M_e_file" "$p")"; return 1; fi
  case $p in *[\"\\]*) err "$(fmt "$M_e_path" "$p")"; return 1 ;; esac
  CHECKED=$p
}
v_secret() {
  [ -n "$1" ] || { err "$M_q_empty"; return 1; }
  CHECKED=$1
}
# ask VAR LABEL DEFAULT VALIDATOR [hidden]: asks until the validator takes the answer; Enter takes the default.
ask() {
  local v
  while :; do
    if [ -n "$3" ]; then printf '%s [%s]: ' "$2" "$3"; else printf '%s: ' "$2"; fi
    if [ "${5:-0}" = 1 ]; then
      IFS= read -rs v || { printf '\n'; exit 1; }
      printf '\n'
    else
      IFS= read -r v || { printf '\n'; exit 1; }
    fi
    [ -n "$v" ] || v=$3
    if "$4" "$v"; then printf -v "$1" '%s' "$CHECKED"; return 0; fi
  done
}
ask_all() {
  local found='' c a VAL='' code
  printf '\n'
  say "$(fmt "$M_q_intro" "$PROJECT")"
  printf '\n'
  for c in /etc/nginx /opt/homebrew/etc/nginx /usr/local/etc/nginx /usr/local/nginx/conf /opt/nginx/conf /usr/local/openresty/nginx/conf; do
    if [ -f "$c/nginx.conf" ]; then found=$c; break; fi
  done
  ask NGINX "$M_q_nginx" "${NGINX:-$found}" v_nginx
  ask INSTALL_DIR "$M_q_install" "$INSTALL_DIR" v_install
  [ -n "$SERVER_NAME" ] || SERVER_NAME=$(hostname -f 2>/dev/null || hostname 2>/dev/null)
  while :; do
    ask SERVER_NAME "$M_q_server" "$SERVER_NAME" v_server
    calls_this "$SERVER_NAME" && break
    warn "$(fmt "$M_w_other" "$SERVER_NAME" "$SERVER_NAME_DEFAULT")"
    printf '%s ' "$M_q_other"
    IFS= read -r a || exit 1
    case $a in [yYsSoO]*) OTHER=1; break ;; esac
    SERVER_NAME=$SERVER_NAME_DEFAULT
  done
  if [ "$WSS" = 1 ]; then
    ask CERT "$M_q_cert" "$CERT" v_file
    ask KEY "$M_q_key" "$KEY" v_file
  fi
  if [ "$HAS_BACKEND" = 1 ] && [ -n "$REQUIRED" ]; then
    if [ -f "$STATE_DIR/backend.env" ]; then
      say "$M_q_kept"
    else
      ENV_TMP=$(umask 077; mktemp "${TMPDIR:-/tmp}/$SLUG-env.XXXXXX") || exit 1
      trap cleanup EXIT
      for c in $REQUIRED; do
        ask VAL "$(fmt "$M_q_secret" "$c")" '' v_secret 1
        printf '%s=%s\n' "$c" "$VAL" >>"$ENV_TMP"
      done
      ENV_SRC=$ENV_TMP
    fi
  fi
  printf '\n%s\n' "$M_q_summary"
  printf '  %s: %s\n' "$M_q_nginx" "$NGINX" "$M_q_install" "$INSTALL_DIR" "$M_q_server" "$SERVER_NAME"
  if [ "$WSS" = 1 ]; then printf '  %s: %s\n' "$M_q_cert" "$CERT" "$M_q_key" "$KEY"; fi
  printf '\n%s ' "$M_q_confirm"
  IFS= read -r a || a=n
  case $a in [nN]*) say "$M_q_cancel"; exit 1 ;; esac
  [ "$(id -u)" -eq 0 ] && return 0
  # Not root: the same script again, with sudo and the answers as its parameters.
  command -v sudo >/dev/null 2>&1 || { err "$M_e_root"; exit 1; }
  say "$M_q_admin"
  set -- "$NGINX" --install-dir "$INSTALL_DIR" --server-name "$SERVER_NAME"
  calls_this "$SERVER_NAME" || set -- "$@" --other-server
  if [ "$WSS" = 1 ]; then set -- "$@" --cert "$CERT" --key "$KEY"; fi
  if [ -n "$ENV_SRC" ]; then set -- "$@" --env-file "$ENV_SRC"; fi
  sudo bash "$SELF" "$@"
  code=$?
  exit "$code"
}
"##;

const LINUX_ACCOUNT: &str = r##"
make_account() {
  id -u "$ACCOUNT" >/dev/null 2>&1 && return 0
  local shell=/bin/false
  [ -x /usr/sbin/nologin ] && shell=/usr/sbin/nologin
  [ -x /sbin/nologin ] && shell=/sbin/nologin
  must useradd --system --user-group --no-create-home --home-dir /nonexistent --shell "$shell" "$ACCOUNT"
  undo "userdel $(q "$ACCOUNT")"
}
"##;

const MACOS_ACCOUNT: &str = r##"
make_account() {
  dscl . -read "/Users/$ACCOUNT" UniqueID >/dev/null 2>&1 && return 0
  local used id=399
  used=$({ dscl . -list /Users UniqueID; dscl . -list /Groups PrimaryGroupID; } | awk '{print $2}' | tr '\n' ' ')
  while [ "$id" -ge 300 ]; do
    case " $used " in *" $id "*) id=$((id - 1)) ;; *) break ;; esac
  done
  [ "$id" -ge 300 ] || fail "$(fmt "$M_e_failed" "dscl")"
  undo "dscl . -delete /Users/$(q "$ACCOUNT"); dscl . -delete /Groups/$(q "$ACCOUNT")"
  must dscl . -create "/Groups/$ACCOUNT"
  must dscl . -create "/Groups/$ACCOUNT" PrimaryGroupID "$id"
  must dscl . -create "/Groups/$ACCOUNT" RealName "$PROJECT"
  must dscl . -create "/Users/$ACCOUNT"
  must dscl . -create "/Users/$ACCOUNT" UserShell /usr/bin/false
  must dscl . -create "/Users/$ACCOUNT" RealName "$PROJECT"
  must dscl . -create "/Users/$ACCOUNT" UniqueID "$id"
  must dscl . -create "/Users/$ACCOUNT" PrimaryGroupID "$id"
  must dscl . -create "/Users/$ACCOUNT" NFSHomeDirectory /var/empty
  must dscl . -create "/Users/$ACCOUNT" IsHidden 1
}
"##;

const LINUX_SERVICE: &str = r##"
UNIT=/etc/systemd/system/$SERVICE.service
service_installed() { [ -f "$UNIT" ]; }
service_stop() {
  service_installed || return 0
  must systemctl stop "$SERVICE"
  undo "systemctl start $(q "$SERVICE")"
}
service_start() {
  if [ -f "$UNIT" ]; then cp -p "$UNIT" "$WORK/unit.prev"; undo "cp -p $(q "$WORK/unit.prev") $(q "$UNIT"); systemctl daemon-reload; systemctl restart $(q "$SERVICE")"
  else undo "systemctl disable --now $(q "$SERVICE"); rm -f $(q "$UNIT"); systemctl daemon-reload"; fi
  cat >"$WORK/unit" <<EOF
[Unit]
Description=$PROJECT (Backend)
After=network.target

[Service]
Type=notify
NotifyAccess=main
User=$ACCOUNT
Group=$ACCOUNT
WorkingDirectory=$INSTALL_DIR
ExecStart=$INSTALL_DIR/bin/$EXE --config $INSTALL_DIR/backend.toml --env-file $STATE_DIR/backend.env --log-file $LOG_DIR/backend.log
Restart=on-failure
RestartSec=3
TimeoutStartSec=60
TimeoutStopSec=30
NoNewPrivileges=true
PrivateTmp=true
ProtectHome=true
ProtectSystem=strict
ReadWritePaths=-$INSTALL_DIR/data -$INSTALL_DIR/assets -$LOG_DIR

[Install]
WantedBy=multi-user.target
EOF
  must cp "$WORK/unit" "$UNIT"
  must chmod 644 "$UNIT"
  must systemctl daemon-reload
  must systemctl enable "$SERVICE"
  systemctl restart "$SERVICE" || { tail -n 20 "$LOG_DIR/backend.log" >&2 2>/dev/null; fail "$(fmt "$M_e_start" "$LOG_DIR/backend.log")"; }
}
service_status_hint() { printf 'systemctl status %s' "$SERVICE"; }
"##;

const MACOS_SERVICE: &str = r##"
PLIST=/Library/LaunchDaemons/$SERVICE.plist
service_installed() { [ -f "$PLIST" ]; }
service_stop() {
  service_installed || return 0
  launchctl bootout "system/$SERVICE" >/dev/null 2>&1
  undo "launchctl bootstrap system $(q "$PLIST")"
}
service_start() {
  if [ -f "$PLIST" ]; then cp -p "$PLIST" "$WORK/plist.prev"; undo "launchctl bootout system/$(q "$SERVICE"); cp -p $(q "$WORK/plist.prev") $(q "$PLIST"); launchctl bootstrap system $(q "$PLIST")"
  else undo "launchctl bootout system/$(q "$SERVICE"); rm -f $(q "$PLIST")"; fi
  cat >"$WORK/plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>$SERVICE</string>
  <key>ProgramArguments</key>
  <array>
    <string>$INSTALL_DIR/bin/$EXE</string>
    <string>--config</string><string>$INSTALL_DIR/backend.toml</string>
    <string>--env-file</string><string>$STATE_DIR/backend.env</string>
    <string>--log-file</string><string>$LOG_DIR/backend.log</string>
  </array>
  <key>UserName</key><string>$ACCOUNT</string>
  <key>GroupName</key><string>$ACCOUNT</string>
  <key>WorkingDirectory</key><string>$INSTALL_DIR</string>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ThrottleInterval</key><integer>10</integer>
  <key>StandardErrorPath</key><string>$LOG_DIR/launchd.err</string>
</dict>
</plist>
EOF
  must cp "$WORK/plist" "$PLIST"
  must chown root:wheel "$PLIST"
  must chmod 644 "$PLIST"
  launchctl bootout "system/$SERVICE" >/dev/null 2>&1
  launchctl bootstrap system "$PLIST" || fail "$(fmt "$M_e_start" "$LOG_DIR/backend.log")"
}
service_status_hint() { printf 'sudo launchctl print system/%s' "$SERVICE"; }
"##;

const MAIN: &str = r##"
# ---- the parameters (before anything is touched) ----
NGINX=''; INSTALL_DIR=''; SERVER_NAME=''; CERT=''; KEY=''; ENV_SRC=''; OTHER=0
SELF=$(abspath "$0")
# No parameter and a person at a terminal (a double-click, or the command typed bare): the script asks.
QUESTIONS=0
if [ $# -eq 0 ] && [ -t 0 ] && [ -t 1 ]; then QUESTIONS=1; fi
while [ $# -gt 0 ]; do
  case $1 in
    -h|--help) usage; exit 0 ;;
    --other-server) OTHER=1; shift ;;
    --install-dir|--server-name|--cert|--key|--env-file)
      [ $# -ge 2 ] || die_usage "$(fmt "$M_e_value" "$1")"
      case $1 in
        --install-dir) INSTALL_DIR=$2 ;;
        --server-name) SERVER_NAME=$2 ;;
        --cert) CERT=$2 ;;
        --key) KEY=$2 ;;
        --env-file) ENV_SRC=$2 ;;
      esac
      shift 2 ;;
    -*) die_usage "$(fmt "$M_e_unknown" "$1")" ;;
    *) if [ -z "$NGINX" ]; then NGINX=$1; shift; else die_usage "$(fmt "$M_e_unknown" "$1")"; fi ;;
  esac
done
[ -n "$NGINX" ] || [ "$QUESTIONS" = 1 ] || die_usage "$M_e_no_nginx"

# What the last run chose is the default of this one; a parameter wins.
LAST_NAME=''; LAST_CALLED=''
if [ -f "$STATE_DIR/install.conf" ]; then
  while IFS='=' read -r k v; do
    case $k in
      NGINX) [ -n "$NGINX" ] || NGINX=$v ;;
      INSTALL_DIR) [ -n "$INSTALL_DIR" ] || INSTALL_DIR=$v ;;
      SERVER_NAME) LAST_NAME=$v; [ -n "$SERVER_NAME" ] || SERVER_NAME=$v ;;
      APPLICATION_CALLS) LAST_CALLED=$v ;;
      CERT) [ -n "$CERT" ] || CERT=$v ;;
      KEY) [ -n "$KEY" ] || KEY=$v ;;
    esac
  done <"$STATE_DIR/install.conf"
fi
[ -n "$INSTALL_DIR" ] || INSTALL_DIR=$INSTALL_DEFAULT
[ -n "$SERVER_NAME" ] || SERVER_NAME=$SERVER_NAME_DEFAULT
if [ "$QUESTIONS" = 1 ]; then ask_all; fi

[ -d "$NGINX" ] || die_usage "$(fmt "$M_e_bad_nginx" "$NGINX")"
NGINX=$(cd "$NGINX" && pwd)
if [ -f "$NGINX/nginx.conf" ]; then CONF=$NGINX/nginx.conf
elif [ -f "$NGINX/conf/nginx.conf" ]; then CONF=$NGINX/conf/nginx.conf
else die_usage "$(fmt "$M_e_bad_nginx" "$NGINX")"; fi
CONF_DIR=$(dirname "$CONF")

case $INSTALL_DIR in /*) ;; *) die_usage "$(fmt "$M_e_path" "$INSTALL_DIR")" ;; esac
case $INSTALL_DIR in *[!A-Za-z0-9._/+-]*) die_usage "$(fmt "$M_e_path" "$INSTALL_DIR")" ;; esac
INSTALL_DIR=${INSTALL_DIR%/}
[ -n "$SERVER_NAME" ] || die_usage "$(fmt "$M_e_server" "--server-name")"
case $SERVER_NAME in *[!A-Za-z0-9._*\ -]*) die_usage "$(fmt "$M_e_name" "$SERVER_NAME")" ;; esac
# A browser names the site in lowercase, whatever was typed: the page, backend.toml and nginx say it the same way.
SERVER_NAME=$(printf '%s' "$SERVER_NAME" | tr 'ABCDEFGHIJKLMNOPQRSTUVWXYZ' 'abcdefghijklmnopqrstuvwxyz')
# The page reaches the server by the first name (spec 119): a real name or address, never a wildcard.
PAGE_HOST=${SERVER_NAME%% *}
if [ "$HAS_BACKEND" = 1 ]; then
  case $PAGE_HOST in _|*'*'*) die_usage "$(fmt "$M_e_host" "$PAGE_HOST")" ;; esac
fi
# A name the application does not call needs a yes, which the last run may have had for this same pair.
if ! calls_this "$SERVER_NAME"; then
  if [ "$SERVER_NAME" = "$LAST_NAME" ] && [ "$SERVER_NAME_DEFAULT" = "$LAST_CALLED" ]; then OTHER=1; fi
  [ "$OTHER" = 1 ] || die_usage "$(fmt "$M_w_other" "$SERVER_NAME" "$SERVER_NAME_DEFAULT") $(fmt "$M_e_other" "--other-server")"
  warn "$(fmt "$M_w_other" "$SERVER_NAME" "$SERVER_NAME_DEFAULT")"
else OTHER=0; fi

if [ "$WSS" = 1 ]; then
  { [ -n "$CERT" ] && [ -n "$KEY" ]; } || die_usage "$(fmt "$M_e_cert" "--cert" "--key")"
  CERT=$(abspath "$CERT"); KEY=$(abspath "$KEY")
  for f in "$CERT" "$KEY"; do
    [ -f "$f" ] || die_usage "$(fmt "$M_e_file" "$f")"
    case $f in *[\"\\]*) die_usage "$(fmt "$M_e_path" "$f")" ;; esac
  done
fi

ENV_DST=$STATE_DIR/backend.env
if [ "$HAS_BACKEND" = 1 ]; then
  if [ -n "$ENV_SRC" ]; then
    [ -f "$ENV_SRC" ] || die_usage "$(fmt "$M_e_file" "$ENV_SRC")"
    ENV_SRC=$(abspath "$ENV_SRC")
    for n in $REQUIRED; do
      grep -Eq "^[[:space:]]*$n[[:space:]]*=" "$ENV_SRC" || die_usage "$(fmt "$M_e_secrets" "$REQUIRED")"
    done
  elif [ -f "$ENV_DST" ]; then ENV_SRC=''
  elif [ -n "$REQUIRED" ]; then die_usage "$(fmt "$M_e_secrets" "$REQUIRED")"
  fi
fi

# ---- the system ----
say "$M_s_check"
[ "$(id -u)" -eq 0 ] || { err "$M_e_root"; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || { err "$(fmt "$M_e_tool" "$1")"; exit 1; }; }
need unzip; need awk; need sed; need grep
if [ "$OS" = linux ]; then need systemctl; need useradd; else need launchctl; need dscl; fi
NGINX_BIN=''
for c in "$NGINX/sbin/nginx" "$NGINX/nginx" /usr/sbin/nginx /usr/local/sbin/nginx /usr/local/bin/nginx /opt/homebrew/bin/nginx /usr/bin/nginx; do
  if [ -x "$c" ] && [ ! -d "$c" ]; then NGINX_BIN=$c; break; fi
done
[ -n "$NGINX_BIN" ] || NGINX_BIN=$(command -v nginx 2>/dev/null || true)
[ -n "$NGINX_BIN" ] || { err "$(fmt "$M_e_tool" "nginx")"; exit 1; }

HERE=$(cd "$(dirname "$0")" && pwd)
[ -f "$HERE/$ZIP" ] || { err "$(fmt "$M_e_zip" "$ZIP")"; exit 1; }
[ "$(sha256_of "$HERE/$ZIP")" = "$ZIP_SHA256" ] || { err "$(fmt "$M_e_hash" "$ZIP")"; exit 1; }

UPDATE=0
if [ "$HAS_BACKEND" = 1 ]; then
  service_installed && UPDATE=1
  if [ "$UPDATE" = 0 ] && tcp_open "$HOST" "$PORT"; then err "$(fmt "$M_e_port" "$PORT")"; exit 1; fi
elif [ -f "$STATE_DIR/install.conf" ]; then UPDATE=1; fi

WORK=$(mktemp -d "${TMPDIR:-/tmp}/$SLUG-install.XXXXXX") || exit 1
trap cleanup EXIT
trap 'fail "$(fmt "$M_e_failed" "$STEP")"' INT TERM

step "$M_s_extract"
must unzip -q "$HERE/$ZIP" -d "$WORK/pkg"
[ "$SERVES" = mobile ] || [ -f "$WORK/pkg/web/index.html" ] || fail "$(fmt "$M_e_file" "web/index.html")"
if [ "$HAS_BACKEND" = 1 ]; then
  [ -f "$WORK/pkg/bin/$EXE" ] || fail "$(fmt "$M_e_file" "bin/$EXE")"
  [ -f "$WORK/pkg/backend.toml" ] || fail "$(fmt "$M_e_file" "backend.toml")"
  # The package names no server (spec 119): the page's address and the Backend's allowed origin get this one's.
  grep -rlIF "$PLACEHOLDER" "$WORK/pkg/web" "$WORK/pkg/backend.toml" >"$WORK/named" 2>/dev/null
  while IFS= read -r f; do
    sed "s/$(esc_re "$PLACEHOLDER")/$PAGE_HOST/g" "$f" >"$WORK/named.tmp" && cat "$WORK/named.tmp" >"$f" || fail "$(fmt "$M_e_failed" "sed")"
  done <"$WORK/named"
fi

# A folder of this package replaces the one of the last run; the old one is kept until the end.
swap_dir() {
  local new=$1 target=$2
  rm -rf "$target.prev"
  if [ -e "$target" ]; then
    must mv "$target" "$target.prev"
    undo "rm -rf $(q "$target"); mv $(q "$target.prev") $(q "$target")"
  else
    undo "rm -rf $(q "$target")"
  fi
  must mv "$new" "$target"
}
# A folder that holds the records of the application is only ever seeded: never replaced, never emptied.
seed_dir() {
  local from=$1 target=$2
  local parent
  [ -d "$target" ] && return 0
  parent=$(dirname "$target")
  if [ ! -d "$parent" ]; then must mkdir -p "$parent"; undo "rmdir $(q "$parent")"; fi
  if [ -d "$from" ]; then must cp -R "$from" "$target"; else must mkdir "$target"; fi
  undo "rm -rf $(q "$target")"
  must chown -R "$ACCOUNT" "$target"
}

# ---- the account, then the files ----
if [ "$HAS_BACKEND" = 1 ]; then
  step "$M_s_account"
  make_account
fi
step "$M_s_files"
if [ ! -d "$INSTALL_DIR" ]; then must mkdir -p "$INSTALL_DIR"; undo "rmdir $(q "$INSTALL_DIR")"; fi
must chmod 755 "$INSTALL_DIR"
if [ "$HAS_BACKEND" = 1 ]; then
  service_stop
fi
if [ "$SERVES" != mobile ]; then
  swap_dir "$WORK/pkg/web" "$INSTALL_DIR/web"
  find "$INSTALL_DIR/web" -type d -exec chmod 755 {} +
  find "$INSTALL_DIR/web" -type f -exec chmod 644 {} +
elif [ -e "$INSTALL_DIR/web" ]; then
  # An earlier package of this application installed a page: this one has none.
  rm -rf "$INSTALL_DIR/web.prev"
  must mv "$INSTALL_DIR/web" "$INSTALL_DIR/web.prev"
  undo "mv $(q "$INSTALL_DIR/web.prev") $(q "$INSTALL_DIR/web")"
fi
# The licence files: an update that fails puts the last run's back.
for f in "$WORK/pkg"/LICENSE* "$WORK/pkg"/NOTICE*; do
  [ -f "$f" ] || continue
  n=$(basename "$f")
  if [ -f "$INSTALL_DIR/$n" ] && cp -p "$INSTALL_DIR/$n" "$WORK/$n.prev"; then
    undo "cp -p $(q "$WORK/$n.prev") $(q "$INSTALL_DIR/$n")"
  else
    undo "rm -f $(q "$INSTALL_DIR/$n")"
  fi
  cp "$f" "$INSTALL_DIR/"
done

if [ "$HAS_BACKEND" = 1 ]; then
  swap_dir "$WORK/pkg/bin" "$INSTALL_DIR/bin"
  must chmod 755 "$INSTALL_DIR/bin" "$INSTALL_DIR/bin/$EXE"
  # The insights this package deploys (spec 117 T59) replace the last run's; a package with none takes them away.
  if [ -d "$WORK/pkg/insights" ]; then
    swap_dir "$WORK/pkg/insights" "$INSTALL_DIR/insights"
    find "$INSTALL_DIR/insights" -type d -exec chmod 755 {} +
    find "$INSTALL_DIR/insights" -type f -exec chmod 644 {} +
  elif [ -e "$INSTALL_DIR/insights" ]; then
    rm -rf "$INSTALL_DIR/insights.prev"
    must mv "$INSTALL_DIR/insights" "$INSTALL_DIR/insights.prev"
    undo "mv $(q "$INSTALL_DIR/insights.prev") $(q "$INSTALL_DIR/insights")"
  fi

  if [ -f "$INSTALL_DIR/backend.toml" ]; then
    cp -p "$INSTALL_DIR/backend.toml" "$WORK/toml.prev"
    undo "cp -p $(q "$WORK/toml.prev") $(q "$INSTALL_DIR/backend.toml")"
    if ! cmp -s "$INSTALL_DIR/backend.toml" "$WORK/pkg/backend.toml"; then
      BAK=$INSTALL_DIR/backend.toml.$(date +%Y%m%d%H%M%S).bak
      must cp -p "$INSTALL_DIR/backend.toml" "$BAK"
      warn "$(fmt "$M_w_toml" "$BAK")"
    fi
  else
    undo "rm -f $(q "$INSTALL_DIR/backend.toml")"
  fi
  must cp "$WORK/pkg/backend.toml" "$INSTALL_DIR/backend.toml"
  must chmod 644 "$INSTALL_DIR/backend.toml"
  # Where the databases are is the operator's to say (BUG-032): the installed file stays, and this package's goes beside it.
  SQL=$INSTALL_DIR/sql-connections.toml
  if [ -f "$WORK/pkg/sql-connections.toml" ]; then
    if [ ! -f "$SQL" ]; then
      undo "rm -f $(q "$SQL")"
      must cp "$WORK/pkg/sql-connections.toml" "$SQL"
      must chmod 644 "$SQL"
    elif ! cmp -s "$SQL" "$WORK/pkg/sql-connections.toml"; then
      must cp "$WORK/pkg/sql-connections.toml" "$SQL.new"
      must chmod 644 "$SQL.new"
      warn "$(fmt "$M_w_sql" "$SQL.new")"
    fi
  fi

  seed_dir "$WORK/pkg/data" "$INSTALL_DIR/data"
  if [ "$HAS_KB" = 1 ]; then seed_dir "$WORK/pkg/assets/KB" "$INSTALL_DIR/assets/KB"; fi

  if [ ! -d "$STATE_DIR" ]; then must mkdir -p "$STATE_DIR"; undo "rmdir $(q "$STATE_DIR")"; fi
  must chmod 755 "$STATE_DIR"
  if [ ! -d "$LOG_DIR" ]; then must mkdir -p "$LOG_DIR"; undo "rm -rf $(q "$LOG_DIR")"; fi
  must chown "$ACCOUNT" "$LOG_DIR"
  must chmod 750 "$LOG_DIR"

  # The secrets: a file only the service's account can read; one the operator gives replaces the last, the last is kept otherwise.
  if [ -f "$ENV_DST" ]; then cp -p "$ENV_DST" "$WORK/env.prev"; undo "cp -p $(q "$WORK/env.prev") $(q "$ENV_DST")"; else undo "rm -f $(q "$ENV_DST")"; fi
  if [ -n "$ENV_SRC" ]; then
    ( umask 077; cp "$ENV_SRC" "$ENV_DST.new" ) || fail "$(fmt "$M_e_failed" "cp")"
    must mv "$ENV_DST.new" "$ENV_DST"
  elif [ ! -f "$ENV_DST" ]; then
    ( umask 077; : >"$ENV_DST" ) || fail "$(fmt "$M_e_failed" "$ENV_DST")"
  fi
  must chown "$ACCOUNT" "$ENV_DST"
  must chmod 600 "$ENV_DST"

  step "$M_s_service"
  service_start
  step "$(fmt "$M_s_wait" "$PORT")"
  n=0
  until tcp_open "$HOST" "$PORT"; do
    n=$((n + 1))
    [ "$n" -le 60 ] || fail "$(fmt "$M_e_start" "$LOG_DIR/backend.log")"
    sleep 1
  done
fi

# ---- nginx ----
step "$M_s_site"
write_site_template
SITE_DIR=''
# The include lines of the http block that name a folder with a wildcard: the folder nginx already reads sites from.
find_site_dir() {
  local pat dir base patterns
  patterns=$(awk '
    /^[ \t]*http[ \t]*\{/ { inhttp = 1; depth = 1; next }
    inhttp {
      line = $0; sub(/#.*/, "", line)
      opens = gsub(/\{/, "{", line); closes = gsub(/\}/, "}", line)
      if (depth == 1 && line ~ /^[ \t]*include[ \t]/ && line ~ /\*/) {
        s = line; sub(/^[ \t]*include[ \t]+/, "", s); sub(/[ \t]*;.*/, "", s); gsub(/"/, "", s); print s
      }
      depth += opens - closes
      if (depth <= 0) inhttp = 0
    }' "$CONF")
  while IFS= read -r pat; do
    [ -n "$pat" ] || continue
    case $pat in /*) ;; *) pat=$CONF_DIR/$pat ;; esac
    dir=$(dirname "$pat"); base=$(basename "$pat")
    case $base in '*.conf'|'*') if [ -d "$dir" ]; then SITE_DIR=$dir; return 0; fi ;; esac
  done <<<"$patterns"
  return 1
}
SITE_FILE=''
if find_site_dir; then
  SITE_FILE=$SITE_DIR/$SLUG.conf
else
  # No directory of sites to put it in: one include line, marked, right after `http {`.
  SITE_FILE=$CONF_DIR/$SLUG.conf
  MARK="# $SLUG: added by its install script"
  if ! grep -qF "$MARK" "$CONF"; then
    grep -Eq '^[[:space:]]*http[[:space:]]*\{' "$CONF" || fail "$(fmt "$M_e_no_http" "$CONF")"
    [ -f "$CONF.$SLUG.bak" ] || cp -p "$CONF" "$CONF.$SLUG.bak"
    cp -p "$CONF" "$WORK/nginx.conf.prev"
    undo "cp -p $(q "$WORK/nginx.conf.prev") $(q "$CONF")"
    awk -v line="    include \"$SITE_FILE\"; $MARK" '{ print } !done && /^[ \t]*http[ \t]*\{/ { print line; done = 1 }' "$CONF" >"$WORK/nginx.conf.new" || fail "$(fmt "$M_e_failed" "awk")"
    must cp "$WORK/nginx.conf.new" "$CONF"
  fi
fi
esc() { printf '%s' "$1" | sed -e 's/[\\&|]/\\&/g'; }
sed -e "s|$(esc_re "$PLACEHOLDER")|$PAGE_HOST|g" -e "s|@SERVER_NAME@|$(esc "$SERVER_NAME")|g" -e "s|@WEB_ROOT@|$(esc "$INSTALL_DIR/web")|g" -e "s|@CERT@|$(esc "$CERT")|g" -e "s|@KEY@|$(esc "$KEY")|g" "$WORK/site.tpl" >"$WORK/site.conf" || fail "$(fmt "$M_e_failed" "sed")"
if [ -f "$SITE_FILE" ]; then cp -p "$SITE_FILE" "$WORK/site.prev"; undo "cp -p $(q "$WORK/site.prev") $(q "$SITE_FILE")"; else undo "rm -f $(q "$SITE_FILE")"; fi
must cp "$WORK/site.conf" "$SITE_FILE"
must chmod 644 "$SITE_FILE"

step "$M_s_test"
"$NGINX_BIN" -t -c "$CONF" >"$WORK/nginx.out" 2>&1 || { cat "$WORK/nginx.out" >&2; fail "$M_e_nginx"; }

step "$M_s_reload"
reload_nginx() {
  if [ "$OS" = linux ] && systemctl is-active --quiet nginx 2>/dev/null; then systemctl reload nginx && return 0; fi
  "$NGINX_BIN" -c "$CONF" -s reload >/dev/null 2>&1
}
reload_nginx || warn "$M_w_nginx_stopped"

# ---- what the next run starts from ----
mkdir -p "$STATE_DIR"
{
  printf 'NGINX=%s\n' "$NGINX"
  printf 'INSTALL_DIR=%s\n' "$INSTALL_DIR"
  printf 'SERVER_NAME=%s\n' "$SERVER_NAME"
  [ -z "$CERT" ] || printf 'CERT=%s\n' "$CERT"
  [ -z "$KEY" ] || printf 'KEY=%s\n' "$KEY"
  [ "$OTHER" = 0 ] || printf 'APPLICATION_CALLS=%s\n' "$SERVER_NAME_DEFAULT"
} >"$STATE_DIR/install.conf"
rm -rf "$INSTALL_DIR/web.prev" "$INSTALL_DIR/bin.prev" "$INSTALL_DIR/insights.prev"

if command -v getenforce >/dev/null 2>&1 && [ "$(getenforce 2>/dev/null)" = Enforcing ]; then
  CONTENT="chcon -R -t httpd_sys_content_t $INSTALL_DIR/web; "
  [ "$SERVES" != mobile ] || CONTENT=''
  warn "$(fmt "$M_w_selinux" "${CONTENT}setsebool -P httpd_can_network_connect 1")"
fi

if [ "$UPDATE" = 1 ]; then say "$M_done_update"; else say "$M_done"; fi
SCHEME=http; [ "$WSS" = 1 ] && SCHEME=https
ADDRESS=$SCHEME://${SERVER_NAME%% *}/
# A package with no site: what the application calls.
[ "$SERVES" = site ] || ADDRESS=wss://${SERVER_NAME%% *}/ws
fmt "$M_d_address\n" "$ADDRESS"
fmt "$M_d_installed\n" "$INSTALL_DIR"
if [ "$HAS_BACKEND" = 1 ]; then
  fmt "$M_d_service\n" "$SERVICE"
  fmt "$M_d_status\n" "$(service_status_hint)"
  fmt "$M_d_log\n" "tail -f $LOG_DIR/backend.log"
fi
exit 0
"##;

#[cfg(test)]
mod tests {
    use super::super::tests::sample;
    use super::super::{Lang, Serves, TargetOs};
    // The tests that run `bash` are for the systems the script is written for. On a Windows machine `bash` is the
    // launcher of the Windows Subsystem for Linux (or nothing), the scripts' text is the same on every machine, and
    // the Linux and macOS jobs of the build workflow run these; a skip line would fail that workflow, so on Windows
    // they are not compiled at all.
    #[cfg(unix)]
    use std::io::Write;
    #[cfg(unix)]
    use std::process::{Command, Stdio};

    #[cfg(unix)]
    fn bash_n(text: &str) -> Result<(), String> {
        let mut c = Command::new("bash").arg("-n").stdin(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
        c.stdin.take().unwrap().write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        let o = c.wait_with_output().map_err(|e| e.to_string())?;
        if o.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&o.stderr).into_owned())
        }
    }

    #[cfg(unix)]
    #[test]
    fn every_script_parses_in_every_language() {
        let started = std::time::Instant::now();
        let mut n = 0;
        for os in [TargetOs::Linux, TargetOs::MacOs] {
            for lang in Lang::ALL {
                for (wss, backend, serves) in [(true, true, Serves::Site), (false, true, Serves::Site), (false, false, Serves::Site), (true, true, Serves::Desktop)] {
                    let mut i = sample(os, lang, wss, backend);
                    i.serves = serves;
                    let text = i.script();
                    bash_n(&text).unwrap_or_else(|e| panic!("{os:?} {lang:?} wss={wss} backend={backend}: {e}"));
                    assert!(text.starts_with("#!/usr/bin/env bash\n"));
                    assert!(!text.to_ascii_lowercase().contains("cobolt"), "a build-only crate name in the script");
                    assert!(text.contains(&format!("ZIP_SHA256='{}'", "0".repeat(64))));
                    n += 1;
                }
            }
        }
        println!("install.sh: {n} scripts (2 systems x 6 languages x 4 shapes) parse with bash -n in {} ms", started.elapsed().as_millis());
    }

    /// The address printed at the end, run for real: the site's, or the one an application installed elsewhere calls.
    #[cfg(unix)]
    #[test]
    fn the_last_lines_print_the_address_of_the_site_or_the_one_the_application_calls() {
        for (serves, wss, want) in [
            (Serves::Site, true, "Address: https://srv.example.com/"),
            (Serves::Site, false, "Address: http://srv.example.com/"),
            (Serves::Desktop, true, "Address the application calls: wss://srv.example.com/ws"),
            (Serves::Mobile, true, "Address the application calls: wss://srv.example.com/ws"),
        ] {
            let mut i = sample(TargetOs::Linux, Lang::En, wss, true);
            i.serves = serves;
            let text = i.script();
            let from = text.find("SCHEME=http; ").expect("the address lines");
            let end = from + text[from..].find("fmt \"$M_d_installed").unwrap();
            let header: String = text.lines().filter(|l| ["SERVES=", "WSS=", "M_d_address="].iter().any(|k| l.starts_with(k))).map(|l| format!("{l}\n")).collect();
            let o = Command::new("bash").arg("-c").arg(format!("set -u\nfmt() {{ printf \"$@\"; }}\nSERVER_NAME='srv.example.com other'\n{header}{}", &text[from..end])).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), want, "{serves:?}: {}", String::from_utf8_lossy(&o.stderr));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_name_with_a_quote_cannot_break_out() {
        let mut i = sample(TargetOs::Linux, Lang::En, true, true);
        i.project = "Bob's \"shop\" $(touch x)";
        let text = i.script();
        bash_n(&text).unwrap();
        assert!(text.contains("PROJECT='Bob'\\''s \"shop\" $(touch x)'"), "quoted with the single-quote rule");
    }

    #[cfg(unix)]
    struct Ran {
        code: i32,
        out: String,
        err: String,
    }

    #[cfg(unix)]
    fn run(script: &std::path::Path, cwd: &std::path::Path, args: &[&str]) -> Ran {
        let o = Command::new("bash").arg(script).args(args).current_dir(cwd).stdin(Stdio::null()).output().expect("bash runs");
        Ran { code: o.status.code().unwrap_or(-1), out: String::from_utf8_lossy(&o.stdout).into_owned(), err: String::from_utf8_lossy(&o.stderr).into_owned() }
    }

    #[cfg(unix)]
    fn is_root() -> bool {
        Command::new("id").arg("-u").output().map(|o| String::from_utf8_lossy(&o.stdout).trim() == "0").unwrap_or(false)
    }

    /// Every file under `dir` with its bytes, in order: what "changed nothing" is measured against.
    #[cfg(unix)]
    fn snapshot(dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
        fn walk(base: &std::path::Path, dir: &std::path::Path, out: &mut Vec<(String, Vec<u8>)>) {
            let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
            entries.sort();
            for p in entries {
                let rel = p.strip_prefix(base).unwrap().display().to_string();
                if p.is_dir() {
                    out.push((format!("{rel}/"), Vec::new()));
                    walk(base, &p, out);
                } else {
                    out.push((rel, std::fs::read(&p).unwrap()));
                }
            }
        }
        let mut v = Vec::new();
        walk(dir, dir, &mut v);
        v
    }

    /// The parameter check comes before the root check, so these run here as an ordinary user and prove that a refusal touches nothing.
    #[cfg(unix)]
    #[test]
    fn the_refusals_that_change_nothing_run_for_real() {
        let started = std::time::Instant::now();
        let mut checks = 0;
        let mut ok = |what: &str, cond: bool| {
            assert!(cond, "{what}");
            checks += 1;
        };
        let tmp = tempfile::tempdir().unwrap();
        let w = tmp.path();
        let nginx = w.join("nginx");
        std::fs::create_dir_all(nginx.join("conf.d")).unwrap();
        std::fs::write(nginx.join("nginx.conf"), "events {}\nhttp {\n    include conf.d/*.conf;\n}\n").unwrap();
        let bare = w.join("bare");
        std::fs::create_dir(&bare).unwrap();
        let cert = w.join("site.pem");
        let key = w.join("site.key");
        std::fs::write(&cert, "x").unwrap();
        std::fs::write(&key, "y").unwrap();
        let env_ok = w.join("ok.env");
        std::fs::write(&env_ok, "CRM_TOKEN=a\nCOOKIE_KEY=b\n").unwrap();
        let env_short = w.join("short.env");
        std::fs::write(&env_short, "CRM_TOKEN=a\n").unwrap();
        let before = snapshot(w);

        for lang in Lang::ALL {
            let i = sample(TargetOs::Linux, lang, true, true);
            let script = w.join(i.script_name());
            std::fs::write(&script, i.script()).unwrap();
            let before_run = snapshot(w);
            let m = |key: &str, slot: &str| super::super::with_slots(super::super::msg(key, lang), |_| slot.to_owned());
            let (nx, cs, ks) = (nginx.to_str().unwrap(), cert.to_str().unwrap(), key.to_str().unwrap());

            let r = run(&script, w, &[]);
            ok("no parameter: exit 2", r.code == 2);
            ok("no parameter: says the nginx folder is required, in the language", r.err.contains(&m("e_no_nginx", "")));
            ok("no parameter: prints the usage with the parameter", r.err.contains("<nginx-folder>") && r.err.contains("--install-dir DIR"));
            let r = run(&script, w, &["--help"]);
            ok("--help: exit 0 and the usage on standard output", r.code == 0 && r.out.contains("<nginx-folder>"));
            let r = run(&script, w, &["/no/such/folder"]);
            ok("a folder that is not there: exit 2 naming it", r.code == 2 && r.err.contains(&m("e_bad_nginx", "/no/such/folder")));
            let r = run(&script, w, &[bare.to_str().unwrap()]);
            ok("a folder without nginx.conf: exit 2", r.code == 2 && r.err.contains(&m("e_bad_nginx", &bare.display().to_string())));
            let r = run(&script, w, &[nx, "--bogus"]);
            ok("an unknown parameter: exit 2 naming it", r.code == 2 && r.err.contains(&m("e_unknown", "--bogus")));
            let r = run(&script, w, &[nx, "--install-dir"]);
            ok("a parameter without its value: exit 2", r.code == 2 && r.err.contains(&m("e_value", "--install-dir")));
            let r = run(&script, w, &[nx, "--env-file", env_ok.to_str().unwrap()]);
            ok("wss:// without a certificate: exit 2", r.code == 2 && r.err.contains(&super::super::with_slots(super::super::msg("e_cert", lang), |n| ["--cert", "--key"][n].to_owned())));
            // Spec 119: a package names no server, so an unattended first install must be given one, and not a wildcard.
            let mut unnamed = sample(TargetOs::Linux, lang, true, true);
            unnamed.server_name = String::new();
            let unnamed_script = w.join(format!("unnamed-{}", i.script_name()));
            std::fs::write(&unnamed_script, unnamed.script()).unwrap();
            let base = [nx, "--cert", cs, "--key", ks, "--env-file", env_ok.to_str().unwrap()];
            let r = run(&unnamed_script, w, &base);
            ok("a package that names no server, no --server-name: exit 2", r.code == 2 && r.err.contains(&m("e_server", "--server-name")));
            for wild in ["_", "*.example.com", "_ app.example.com"] {
                let r = run(&unnamed_script, w, &[&base[..], &["--server-name", wild]].concat());
                ok("a wildcard as the page's server: exit 2 naming it", r.code == 2 && r.err.contains(&m("e_host", wild.split(' ').next().unwrap())));
            }
            std::fs::remove_file(&unnamed_script).unwrap();
            let r = run(&script, w, &[nx, "--cert", cs, "--key", ks]);
            ok("secrets required and no environment file: exit 2 naming them", r.code == 2 && r.err.contains("CRM_TOKEN, COOKIE_KEY"));
            let r = run(&script, w, &[nx, "--cert", cs, "--key", ks, "--env-file", env_short.to_str().unwrap()]);
            ok("an environment file that lacks one of them: exit 2", r.code == 2 && r.err.contains("CRM_TOKEN, COOKIE_KEY"));
            let r = run(&script, w, &[nx, "--cert", cs, "--key", ks, "--env-file", env_ok.to_str().unwrap(), "--install-dir", "/opt/my app"]);
            ok("an installation folder with a space: exit 2", r.code == 2 && r.err.contains(&m("e_path", "/opt/my app")));
            let r = run(&script, w, &[nx, "--cert", cs, "--key", ks, "--env-file", env_ok.to_str().unwrap(), "--install-dir", "relative/dir"]);
            ok("a relative installation folder: exit 2", r.code == 2);
            let r = run(&script, w, &[nx, "--cert", "/no/cert.pem", "--key", ks, "--env-file", env_ok.to_str().unwrap()]);
            ok("a certificate that is not a file: exit 2 naming it", r.code == 2 && r.err.contains(&m("e_file", "/no/cert.pem")));
            if !is_root() {
                let r = run(&script, w, &[nx, "--cert", cs, "--key", ks, "--env-file", env_ok.to_str().unwrap()]);
                ok("everything right, not root: stops at the root check (exit 1)", r.code == 1 && r.err.contains(&m("e_root", "")));
                ok("and says that it is checking before it stops", r.out.contains(&m("s_check", "")));
            }
            ok("none of the refusals changed anything the run could reach", snapshot(w) == before_run);
        }
        ok("nginx folder, certificate, key and environment files are as they were", snapshot(w).iter().filter(|(p, _)| !p.ends_with(".sh")).cloned().collect::<Vec<_>>() == before.iter().filter(|(p, _)| !p.ends_with(".sh")).cloned().collect::<Vec<_>>());
        println!("install.sh refusals: {checks} checks, 0 failed, 6 languages, run as {} in {} ms", if is_root() { "root (root-check case skipped)" } else { "an ordinary user" }, started.elapsed().as_millis());
    }

    /// Spec 127 R5 (AC4): a phone's application calls the server it was built with. Another name stops an unattended run,
    /// in the package's language, with nothing changed; `--other-server`, or the yes of the last run for the same pair,
    /// goes on with the warning. The application's own name, in any letters, says nothing.
    #[cfg(unix)]
    #[test]
    fn a_server_the_application_does_not_call_needs_a_yes() {
        let mut checks = 0;
        let mut ok = |what: &str, cond: bool, r: &Ran| {
            assert!(cond, "{what}\n--- output ---\n{}\n--- errors ---\n{}", r.out, r.err);
            checks += 1;
        };
        let tmp = tempfile::tempdir().unwrap();
        let w = tmp.path().canonicalize().unwrap();
        let (nginx, state) = (w.join("nginx"), w.join("state"));
        std::fs::create_dir_all(nginx.join("conf.d")).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(nginx.join("nginx.conf"), "events {}\nhttp {\n    include conf.d/*.conf;\n}\n").unwrap();
        for (name, text) in [("site.pem", "x"), ("site.key", "y"), ("ok.env", "CRM_TOKEN=a\nCOOKIE_KEY=b\n")] {
            std::fs::write(w.join(name), text).unwrap();
        }
        let at = |name: &str| w.join(name).display().to_string();
        let (nx, cert, key, env) = (at("nginx"), at("site.pem"), at("site.key"), at("ok.env"));
        let base = [nx.as_str(), "--cert", &cert, "--key", &key, "--env-file", &env];
        let is_root = is_root();
        for lang in Lang::ALL {
            let mut i = sample(TargetOs::Linux, lang, true, true);
            i.serves = super::super::Serves::Mobile;
            let script = w.join(i.script_name());
            // The answers of the last run are read from a folder of this test.
            std::fs::write(&script, i.script().replace("STATE_DIR=/etc/$SLUG", &format!("STATE_DIR='{}'", state.display()))).unwrap();
            let before = snapshot(&w);
            let warning = |name: &str| super::super::with_slots(super::super::msg("w_other", lang), |n| [name, "oficina.example.com"][n].to_owned());
            let yes = super::super::with_slots(super::super::msg("e_other", lang), |_| "--other-server".into());

            let r = run(&script, &w, &[&base[..], &["--server-name", "backup.example.com"]].concat());
            ok("another name: exit 2, why, and the parameter that says yes", r.code == 2 && r.err.contains(&warning("backup.example.com")) && r.err.contains(&yes), &r);
            let r = run(&script, &w, &["--help"]);
            ok("the usage lists the parameter", r.code == 0 && r.out.contains("--other-server"), &r);
            // The next cases go on to the check that stops an ordinary user; root would install.
            if !is_root {
                let r = run(&script, &w, &[&base[..], &["--server-name", "backup.example.com", "--other-server"]].concat());
                ok("--other-server: the warning, and on to the root check", r.code == 1 && r.err.contains(&warning("backup.example.com")) && r.err.contains(super::super::msg("e_root", lang)), &r);
                for own in ["oficina.example.com", "Oficina.Example.COM", "www.example.com oficina.example.com", "www.other.example *.example.com"] {
                    let r = run(&script, &w, &[&base[..], &["--server-name", own]].concat());
                    ok("the name the application calls: nothing is said", r.code == 1 && !r.err.contains("oficina.example.com"), &r);
                }
                std::fs::write(state.join("install.conf"), "SERVER_NAME=backup.example.com\nAPPLICATION_CALLS=oficina.example.com\n").unwrap();
                let r = run(&script, &w, &base);
                ok("the same pair as the last run: the warning, not the question again", r.code == 1 && r.err.contains(&warning("backup.example.com")), &r);
                let r = run(&script, &w, &[&base[..], &["--server-name", "third.example.com"]].concat());
                ok("a third name needs its own yes", r.code == 2 && r.err.contains(&warning("third.example.com")), &r);
                std::fs::write(state.join("install.conf"), "SERVER_NAME=backup.example.com\nAPPLICATION_CALLS=old.example.com\n").unwrap();
                let r = run(&script, &w, &base);
                ok("the application now calls a server the last yes was not about", r.code == 2 && r.err.contains(&warning("backup.example.com")), &r);
                std::fs::remove_file(state.join("install.conf")).unwrap();
            }
            ok("none of it changed anything", snapshot(&w) == before, &r);
        }
        // A Web project's installer has neither the question nor the parameter's line.
        let i = sample(TargetOs::Linux, Lang::En, true, true);
        let script = w.join("web.sh");
        std::fs::write(&script, i.script()).unwrap();
        let r = run(&script, &w, &["--help"]);
        ok("a site's usage has no such parameter", r.code == 0 && !r.out.contains("--other-server"), &r);
        println!("install.sh, another server's name: {checks} checks, 0 failed");
    }

    /// Spec 119: the step that writes the server's name in place of the stand-in host, run on a package's files: the page's
    /// address, its security header, `_headers` and the Backend's allowed origin get the name; a binary file and a file
    /// without the stand-in are left byte for byte.
    #[cfg(unix)]
    #[test]
    fn the_server_name_replaces_the_stand_in_in_the_page_and_the_backend_settings() {
        let text = sample(TargetOs::Linux, Lang::En, true, true).script();
        let helper = text.lines().find(|l| l.starts_with("esc_re()")).expect("esc_re is in the script");
        let start = text.find("  grep -rlIF \"$PLACEHOLDER\"").expect("the step is in the script");
        let end = start + text[start..].find("done <\"$WORK/named\"\n").unwrap() + "done <\"$WORK/named\"\n".len();
        let step = &text[start..end];
        let tmp = tempfile::tempdir().unwrap();
        let pkg = tmp.path().join("pkg");
        std::fs::create_dir_all(pkg.join("web").join("forms")).unwrap();
        let ph = super::super::SERVER_PLACEHOLDER;
        let files = [
            ("web/config.json", format!("{{\"backend\":{{\"origins\":[\"wss://{ph}\"]}}}}")),
            ("web/index.html", format!("<meta http-equiv=\"Content-Security-Policy\" content=\"connect-src 'self' wss://{ph}\">")),
            ("web/_headers", format!("Content-Security-Policy: connect-src 'self' wss://{ph}\n")),
            ("backend.toml", format!("[server]\nallowed_origins = [\"https://{ph}\"]\n")),
            ("web/forms/A.json", "{\"untouched\":true}".to_owned()),
        ];
        for (f, t) in &files {
            std::fs::write(pkg.join(f), t).unwrap();
        }
        let binary: Vec<u8> = [&[0u8, 97, 115, 109][..], ph.as_bytes(), &[0u8; 8]].concat();
        std::fs::write(pkg.join("web").join("app.wasm"), &binary).unwrap();
        let script = format!("set -u\nfail() {{ echo \"FAIL $1\" >&2; exit 1; }}\nfmt() {{ printf '%s' \"$1\"; }}\nM_e_failed=failed\n{helper}\nWORK={w}\nPLACEHOLDER={ph}\nPAGE_HOST=MacBook-Pro.local\n{step}", w = tmp.path().display());
        let out = std::process::Command::new("bash").arg("-c").arg(&script).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        for (f, t) in &files {
            let now = std::fs::read_to_string(pkg.join(f)).unwrap();
            assert_eq!(now, t.replace(ph, "MacBook-Pro.local"), "{f}");
            assert!(!now.contains(ph), "{f}");
        }
        assert!(std::fs::read_to_string(pkg.join("web/config.json")).unwrap().contains("wss://MacBook-Pro.local"));
        assert!(std::fs::read_to_string(pkg.join("backend.toml")).unwrap().contains("https://MacBook-Pro.local"));
        assert_eq!(std::fs::read(pkg.join("web").join("app.wasm")).unwrap(), binary, "a binary file is not edited");
        // The site the script writes for nginx gets the name in its security header too.
        assert!(text.contains("sed -e \"s|$(esc_re \"$PLACEHOLDER\")|$PAGE_HOST|g\""), "the nginx site is named too");
    }

    /// BUG-032: the package's SQL connections are installed beside `backend.toml` once. What the operator wrote there stays, and
    /// a package that brings something else leaves its file beside it and says so.
    #[cfg(unix)]
    #[test]
    fn the_sql_connections_are_installed_once_and_the_operators_file_stays() {
        let text = sample(TargetOs::Linux, Lang::En, true, true).script();
        let start = text.find("  # Where the databases are is the operator's to say").expect("the step is in the script");
        let end = start + text[start..].find("\n  fi\n").unwrap() + "\n  fi\n".len();
        let step = &text[start..end];
        let tmp = tempfile::tempdir().unwrap();
        let (pkg, install) = (tmp.path().join("pkg"), tmp.path().join("install"));
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::create_dir_all(&install).unwrap();
        let run = |brings: Option<&str>| -> String {
            let _ = std::fs::remove_file(pkg.join("sql-connections.toml"));
            if let Some(t) = brings {
                std::fs::write(pkg.join("sql-connections.toml"), t).unwrap();
            }
            let script = format!(
                "set -eu\nq() {{ printf '%s' \"$1\"; }}\nundo() {{ :; }}\nmust() {{ \"$@\"; }}\nwarn() {{ echo \"$1\"; }}\nfmt() {{ printf '%s %s' \"$1\" \"$2\"; }}\nM_w_sql=kept\nWORK={}\nINSTALL_DIR={}\n{step}",
                tmp.path().display(),
                install.display()
            );
            let out = std::process::Command::new("bash").arg("-c").arg(&script).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        let read = |name: &str| std::fs::read_to_string(install.join(name)).ok();
        assert_eq!(run(None), "");
        assert_eq!(read("sql-connections.toml"), None, "a project with no connection installs no file");
        assert_eq!(run(Some("first")), "");
        assert_eq!(read("sql-connections.toml").as_deref(), Some("first"));
        assert_eq!((run(Some("first")).as_str(), read("sql-connections.toml.new")), ("", None), "the same file says nothing");
        std::fs::write(install.join("sql-connections.toml"), "the operator's").unwrap();
        assert!(run(Some("second")).starts_with("kept ") && read("sql-connections.toml").as_deref() == Some("the operator's"));
        assert_eq!(read("sql-connections.toml.new").as_deref(), Some("second"));
    }

    /// Spec 117 T59/T60: the step that installs the package's insights beside the Backend, run three times on one folder:
    /// a first package with insights, a second that replaces them (the old ones kept until the end, as `web/` is), and a
    /// third with none, which takes them away so the Backend serves no stale deployment. Undoing restores each.
    #[cfg(unix)]
    #[test]
    fn the_insights_are_installed_beside_the_backend_and_taken_away_with_the_package() {
        let text = sample(TargetOs::Linux, Lang::En, true, true).script();
        let helper = |name: &str| {
            let start = text.find(&format!("\n{name}() {{")).unwrap_or_else(|| panic!("{name} is in the script")) + 1;
            let end = start + text[start..].find("\n}\n").unwrap() + 3;
            text[start..end].to_owned()
        };
        let one_line = |name: &str| text.lines().find(|l| l.starts_with(&format!("{name}() {{"))).unwrap_or_else(|| panic!("{name}")).to_owned();
        let start = text.find("  # The insights this package deploys").expect("the step is in the script");
        let end = start + text[start..].find("\n  fi\n").unwrap() + "\n  fi\n".len();
        let step = &text[start..end];
        let cleanup = text.lines().find(|l| l.starts_with("rm -rf \"$INSTALL_DIR/web.prev\"")).unwrap();
        assert!(cleanup.contains("\"$INSTALL_DIR/insights.prev\""), "{cleanup}");

        let tmp = tempfile::tempdir().unwrap();
        let (work, install) = (tmp.path().join("work"), tmp.path().join("install"));
        std::fs::create_dir_all(&install).unwrap();
        let run = |pkg: &[(&str, &str)], then: &str| {
            let _ = std::fs::remove_dir_all(&work);
            for (f, t) in pkg {
                let p = work.join("pkg").join(f);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, t).unwrap();
            }
            std::fs::create_dir_all(work.join("pkg")).unwrap();
            let script = format!(
                "set -u\nUNDO=()\nfail() {{ echo \"FAIL $1\" >&2; exit 1; }}\nfmt() {{ printf '%s' \"$1\"; }}\nM_e_failed=failed\n{}\n{}\n{}\n{}\nWORK={}\nINSTALL_DIR={}\n{step}{then}\n",
                one_line("q"),
                one_line("undo"),
                one_line("must"),
                helper("swap_dir"),
                work.display(),
                install.display()
            );
            let out = std::process::Command::new("bash").arg("-c").arg(&script).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        };
        let read = |rel: &str| std::fs::read_to_string(install.join(rel)).ok();
        let undo_all = "\nfor ((i=${#UNDO[@]}-1; i>=0; i--)); do eval \"${UNDO[$i]}\"; done";

        run(&[("insights/sales/target.toml", "v1"), ("insights/sales/versions/v0001/SHA256SUMS", "x")], &format!("\n{cleanup}"));
        assert_eq!(read("insights/sales/target.toml").as_deref(), Some("v1"), "a first package installs its insights");
        run(&[("insights/sales/target.toml", "v2")], "");
        assert_eq!((read("insights/sales/target.toml").as_deref(), read("insights.prev/sales/target.toml").as_deref()), (Some("v2"), Some("v1")), "a second replaces them, keeping the old until the end");
        assert!(read("insights/sales/versions/v0001/SHA256SUMS").is_none(), "nothing of the old deployment is left in the new one");
        run(&[], &format!("\n{cleanup}"));
        assert!(!install.join("insights").exists() && !install.join("insights.prev").exists(), "a package with no insights takes them away");
        run(&[("insights/sales/target.toml", "v3")], &format!("\n{cleanup}"));
        run(&[], undo_all);
        assert_eq!(read("insights/sales/target.toml").as_deref(), Some("v3"), "undoing a package with none puts them back");
        run(&[("insights/sales/target.toml", "v4")], undo_all);
        assert_eq!(read("insights/sales/target.toml").as_deref(), Some("v3"), "undoing a package with insights puts the last ones back");
    }

    /// BUG-046: an update that failed took the licence files of the installed application away. Undoing puts back the
    /// last run's, and removes only a file this run brought.
    #[cfg(unix)]
    #[test]
    fn undoing_an_update_puts_the_licence_files_back() {
        let text = sample(TargetOs::Linux, Lang::En, true, true).script();
        let one_line = |name: &str| text.lines().find(|l| l.starts_with(&format!("{name}() {{"))).unwrap_or_else(|| panic!("{name}")).to_owned();
        let start = text.find("# The licence files:").expect("the step is in the script");
        let end = start + text[start..].find("\ndone\n").unwrap() + "\ndone\n".len();
        let tmp = tempfile::tempdir().unwrap();
        let (work, install) = (tmp.path().join("work"), tmp.path().join("in stall"));
        std::fs::create_dir_all(work.join("pkg")).unwrap();
        std::fs::create_dir_all(&install).unwrap();
        for (f, t) in [("LICENSE", "new"), ("NOTICE", "new"), ("NOTICE-RUNTIME.txt", "new")] {
            std::fs::write(work.join("pkg").join(f), t).unwrap();
        }
        for f in ["LICENSE", "NOTICE"] {
            std::fs::write(install.join(f), "old").unwrap();
        }
        let run = |then: &str| {
            let script = format!("set -u\nUNDO=()\n{}\n{}\nWORK={}\nINSTALL_DIR='{}'\n{}{then}\n", one_line("q"), one_line("undo"), work.display(), install.display(), &text[start..end]);
            let out = std::process::Command::new("bash").arg("-c").arg(&script).output().unwrap();
            assert!(out.status.success() && out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
        };
        let read = |f: &str| std::fs::read_to_string(install.join(f)).ok();
        run("\nfor ((i=${#UNDO[@]}-1; i>=0; i--)); do eval \"${UNDO[$i]}\"; done");
        assert_eq!((read("LICENSE").as_deref(), read("NOTICE").as_deref(), read("NOTICE-RUNTIME.txt")), (Some("old"), Some("old"), None));
        run("");
        assert_eq!((read("LICENSE").as_deref(), read("NOTICE-RUNTIME.txt").as_deref()), (Some("new"), Some("new")), "an update that works installs this package's");
    }

    /// 2.1.95: a browser sends the site's name in lowercase, so the name typed is written in lowercase in the page, in
    /// `backend.toml` and in the nginx site: `MacBook-Pro.local` installs as `macbook-pro.local`.
    #[cfg(unix)]
    #[test]
    fn the_server_name_is_written_in_lowercase() {
        let text = sample(TargetOs::MacOs, Lang::En, true, true).script();
        let line = text.lines().find(|l| l.starts_with("SERVER_NAME=$(printf")).expect("the name is lowercased");
        let (check, lower, page) = (text.find("die_usage \"$(fmt \"$M_e_name\"").unwrap(), text.find(line).unwrap(), text.find("PAGE_HOST=${SERVER_NAME%% *}").unwrap());
        assert!(check < lower && lower < page, "lowercased after the check and before the page host is taken");
        for (typed, written) in [("MacBook-Pro.local", "macbook-pro.local"), ("APP.Example.COM www.Example.com", "app.example.com www.example.com"), ("10.0.0.7", "10.0.0.7")] {
            let out = std::process::Command::new("bash").arg("-c").arg(format!("SERVER_NAME='{typed}'\n{line}\nprintf '%s' \"$SERVER_NAME\"")).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout), written, "{typed}");
        }
    }

    /// The part of the script that decides which folder nginx already reads sites from, run on the layouts of the systems.
    #[cfg(unix)]
    #[test]
    fn the_site_goes_where_nginx_already_reads_sites_from() {
        let text = sample(TargetOs::Linux, Lang::En, false, true).script();
        let start = text.find("find_site_dir() {").expect("the function is in the script");
        let end = start + text[start..].find("\n}\n").unwrap() + 3;
        let function = &text[start..end];
        let decide = |layout: &str, dirs: &[&str]| -> Option<String> {
            let tmp = tempfile::tempdir().unwrap();
            let base = tmp.path().canonicalize().unwrap();
            for d in dirs {
                std::fs::create_dir_all(base.join(d)).unwrap();
            }
            let conf = base.join("nginx.conf");
            std::fs::write(&conf, layout.replace("@BASE@", base.to_str().unwrap())).unwrap();
            let o = Command::new("bash")
                .arg("-c")
                .arg(format!("CONF={c}; CONF_DIR={d}; SITE_DIR=''; {function}\nif find_site_dir; then printf '%s' \"$SITE_DIR\"; else printf 'NONE'; fi", c = conf.display(), d = base.display()))
                .output()
                .unwrap();
            let out = String::from_utf8_lossy(&o.stdout).into_owned();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            if out == "NONE" {
                None
            } else {
                Some(out.strip_prefix(base.to_str().unwrap()).unwrap_or(&out).trim_start_matches('/').to_owned())
            }
        };
        let debian = "load_module x;\ninclude @BASE@/modules-enabled/*.conf;\nevents {}\nhttp {\n    include @BASE@/mime.types;\n    include @BASE@/conf.d/*.conf;\n    include @BASE@/sites-enabled/*;\n}\n";
        let rhel = "events {}\nhttp {\n    include /etc/nginx/mime.types;\n    include @BASE@/conf.d/*.conf;\n}\n";
        let homebrew = "events {}\nhttp {\n    include mime.types;\n    include servers/*;\n}\n";
        let windows = "events {}\nhttp {\n    include mime.types;\n    server { listen 80; }\n}\n";
        let in_server = "events {}\nhttp {\n    server {\n        include snippets/*.conf;\n    }\n}\n";
        let commented = "events {}\nhttp {\n    # include conf.d/*.conf;\n}\n";
        let started = std::time::Instant::now();
        let cases: [(&str, Option<String>, Option<&str>); 8] = [
            ("Debian: conf.d before sites-enabled, modules-enabled ignored", decide(debian, &["modules-enabled", "conf.d", "sites-enabled"]), Some("conf.d")),
            ("Debian with only sites-enabled on disk", decide(debian, &["modules-enabled", "sites-enabled"]), Some("sites-enabled")),
            ("RHEL: absolute conf.d", decide(rhel, &["conf.d"]), Some("conf.d")),
            ("Homebrew: servers/*", decide(homebrew, &["servers"]), Some("servers")),
            ("nginx for Windows: no wildcard include", decide(windows, &["conf"]), None),
            ("an include inside a server block is not a folder of sites", decide(in_server, &["snippets"]), None),
            ("a commented include does not count", decide(commented, &["conf.d"]), None),
            ("the folder the include names is not there", decide(rhel, &[]), None),
        ];
        for (what, got, want) in &cases {
            assert_eq!(got.as_deref(), *want, "{what}");
        }
        println!("nginx layouts: {} cases, 0 failed, {} ms", cases.len(), started.elapsed().as_millis());
    }

    /// Found by running the script in a systemd container (spec 113, T16): the account step sat between two
    /// "installing the files" lines, so the step was said twice.
    #[test]
    fn each_step_is_said_once_in_the_order_it_runs() {
        for os in [TargetOs::Linux, TargetOs::MacOs] {
            for backend in [true, false] {
                let text = sample(os, Lang::En, true, backend).script();
                let order: Vec<usize> = ["M_s_extract", "M_s_account", "M_s_files", "M_s_service", "M_s_site", "M_s_test", "M_s_reload"]
                    .iter()
                    .filter_map(|key| {
                        let needle = format!("step \"${key}\"");
                        assert!(text.matches(&needle).count() <= 1, "{key} is said more than once ({os:?}, backend {backend})");
                        text.find(&needle)
                    })
                    .collect();
                assert!(order.windows(2).all(|w| w[0] < w[1]), "the steps are said in the order they run ({os:?}, backend {backend}): {order:?}");
            }
        }
    }

    #[test]
    fn the_script_asks_for_the_nginx_folder_and_nothing_else_is_mandatory() {
        let t = sample(TargetOs::Linux, Lang::En, false, true).script();
        // Required unless the script asks for it (no parameter at a terminal, spec 118 R8).
        assert!(t.contains("[ -n \"$NGINX\" ] || [ \"$QUESTIONS\" = 1 ] || die_usage \"$M_e_no_nginx\""));
        assert!(t.contains("if [ $# -eq 0 ] && [ -t 0 ] && [ -t 1 ]; then QUESTIONS=1; fi"));
        assert!(t.contains("<nginx-folder> [options]") && t.contains("--install-dir DIR") && t.contains("--env-file FILE"));
        assert!(!t.contains("--cert FILE"), "no certificate asked for without wss://");
        let w = sample(TargetOs::Linux, Lang::Pt, true, true).script();
        assert!(w.contains("--cert FILE") && w.contains("--key FILE") && w.contains("obrigatório"));
    }

    /// The script run in a pseudo-terminal, as a person at a terminal runs it: what it prints, what it was answered.
    #[cfg(unix)]
    struct Pty {
        master: std::fs::File,
        out: std::sync::Arc<std::sync::Mutex<String>>,
        child: std::process::Child,
    }

    #[cfg(unix)]
    impl Pty {
        fn spawn(script: &std::path::Path, cwd: &std::path::Path, path_env: &str, tmpdir: &std::path::Path) -> Pty {
            use std::os::fd::FromRawFd;
            let (mut m, mut s) = (0, 0);
            // SAFETY: openpty writes two descriptors it opened into `m` and `s`; the null pointers ask for no name, no settings and no size.
            let rc = unsafe { libc::openpty(&mut m, &mut s, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
            assert_eq!(rc, 0, "openpty");
            // SAFETY: `dup` of a descriptor this function owns; each copy is owned by exactly one `File` below.
            let slave = |_: u8| unsafe { std::fs::File::from_raw_fd(libc::dup(s)) };
            let child = Command::new("bash")
                .arg(script)
                .current_dir(cwd)
                .env("PATH", path_env)
                .env("TMPDIR", tmpdir)
                .stdin(Stdio::from(slave(0)))
                .stdout(Stdio::from(slave(1)))
                .stderr(Stdio::from(slave(2)))
                .spawn()
                .expect("bash runs");
            // SAFETY: both are descriptors openpty gave this function: the slave is closed here (the child holds its copies), the master becomes a `File`.
            let master = unsafe {
                libc::close(s);
                std::fs::File::from_raw_fd(m)
            };
            let out = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
            let mut reader = master.try_clone().unwrap();
            let sink = out.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                // The read ends with an error (EIO on Linux) or 0 once the child and its copies are gone.
                while let Ok(n) = std::io::Read::read(&mut reader, &mut buf) {
                    if n == 0 {
                        break;
                    }
                    sink.lock().unwrap().push_str(&String::from_utf8_lossy(&buf[..n]));
                }
            });
            Pty { master, out, child }
        }

        /// Wait until the output holds `needle` `times` times (a prompt asked again is the same text twice).
        fn wait_for(&self, needle: &str, times: usize) {
            let started = std::time::Instant::now();
            while self.out.lock().unwrap().matches(needle).count() < times {
                assert!(started.elapsed().as_secs() < 20, "waited for {needle:?} x{times}; the output was:\n{}", self.out.lock().unwrap());
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }

        fn answer(&mut self, text: &str) {
            self.master.write_all(format!("{text}\n").as_bytes()).unwrap();
        }

        fn finish(mut self) -> (i32, String) {
            let started = std::time::Instant::now();
            let code = loop {
                if let Some(status) = self.child.try_wait().unwrap() {
                    break status.code().unwrap_or(-1);
                }
                assert!(started.elapsed().as_secs() < 20, "the script did not end; the output was:\n{}", self.out.lock().unwrap());
                std::thread::sleep(std::time::Duration::from_millis(20));
            };
            std::thread::sleep(std::time::Duration::from_millis(100));
            let out = self.out.lock().unwrap().clone();
            (code, out)
        }
    }

    /// Spec 118 AC4 (R6, R7): with no parameter at a terminal, the script asks each question in order, asks again after an
    /// answer that is not valid, takes the default on Enter, does not show a secret, and starts itself with `sudo` and the
    /// answers as parameters, the secrets in a file of their own that is gone afterwards. Answering *no* calls nothing.
    #[cfg(unix)]
    #[test]
    fn the_questions_are_asked_at_a_terminal_and_the_answers_go_to_sudo() {
        if is_root() {
            println!("install.sh questions: skipped, this test runs as an ordinary user (root asks no password and calls no sudo)");
            return;
        }
        let started = std::time::Instant::now();
        let tmp = tempfile::tempdir().unwrap();
        let w = tmp.path().canonicalize().unwrap();
        let nginx = w.join("my nginx");
        std::fs::create_dir_all(&nginx).unwrap();
        std::fs::write(nginx.join("nginx.conf"), "events {}\nhttp {\n}\n").unwrap();
        let (cert, key) = (w.join("site.pem"), w.join("site.key"));
        std::fs::write(&cert, "x").unwrap();
        std::fs::write(&key, "y").unwrap();
        // A stand-in sudo: it records the command it was given and the environment file it names.
        let (bin, rec) = (w.join("bin"), w.join("rec"));
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&rec).unwrap();
        let sudo = bin.join("sudo");
        std::fs::write(&sudo, format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{r}/args'\nprev=''\nfor a; do if [ \"$prev\" = --env-file ]; then cat \"$a\" > '{r}/env'; ls -l \"$a\" > '{r}/mode'; fi; prev=$a; done\nexit 7\n", r = rec.display())).unwrap();
        std::fs::set_permissions(&sudo, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let path_env = format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", bin.display());
        let envs = w.join("envtmp");
        std::fs::create_dir_all(&envs).unwrap();

        let i = sample(TargetOs::Linux, Lang::En, true, true);
        let script = w.join(i.script_name());
        std::fs::write(&script, i.script()).unwrap();
        let m = |key: &str| super::super::msg(key, Lang::En).to_owned();

        let mut p = Pty::spawn(&script, &w, &path_env, &envs);
        p.wait_for(&m("q_nginx"), 1);
        p.answer("/no/such/folder");
        p.wait_for(&m("q_nginx"), 2);
        // Dropped from a Finder window into Terminal: the space escaped.
        p.answer(&nginx.display().to_string().replace(' ', "\\ "));
        p.wait_for(&format!("{} [/opt/power-oficina]: ", m("q_install")), 1);
        p.answer("");
        p.wait_for(&format!("{} [oficina.example.com]: ", m("q_server")), 1);
        p.answer("");
        p.wait_for(&m("q_cert"), 1);
        p.answer(&format!("'{}'", cert.display()));
        p.wait_for(&m("q_key"), 1);
        p.answer(&key.display().to_string());
        let secret = super::super::with_slots(&m("q_secret"), |_| "CRM_TOKEN".into());
        p.wait_for(&secret, 1);
        p.answer("");
        p.wait_for(&secret, 2);
        p.answer("tok-one-2026");
        p.wait_for(&super::super::with_slots(&m("q_secret"), |_| "COOKIE_KEY".into()), 1);
        p.answer("ck=two");
        p.wait_for(&m("q_confirm"), 1);
        p.answer("");
        let (code, out) = p.finish();

        let mut checks = 0;
        let mut ok = |what: &str, cond: bool| {
            assert!(cond, "{what}\n--- output ---\n{out}");
            checks += 1;
        };
        ok("the intro names the project", out.contains(&super::super::with_slots(&m("q_intro"), |_| "Power Oficina".into())));
        ok("a folder with no nginx.conf is refused and asked again", out.contains(&super::super::with_slots(super::super::msg("e_bad_nginx", Lang::En), |_| "/no/such/folder".into())));
        ok("an empty secret is refused and asked again", out.contains(&m("q_empty")));
        ok("no secret is shown", !out.contains("tok-one-2026") && !out.contains("ck=two"));
        ok("the summary is shown before the confirmation", out.contains(&m("q_summary")) && out.contains(&format!("{}: {}", m("q_install"), "/opt/power-oficina")));
        ok("it says administrator rights are needed", out.contains(&m("q_admin")));
        ok("the exit code is sudo's", code == 7);
        let args: Vec<String> = std::fs::read_to_string(rec.join("args")).expect("sudo was called").lines().map(str::to_owned).collect();
        let want_head = ["bash".to_owned(), script.display().to_string(), nginx.display().to_string(), "--install-dir".into(), "/opt/power-oficina".into(), "--server-name".into(), "oficina.example.com".into(), "--cert".into(), cert.display().to_string(), "--key".into(), key.display().to_string(), "--env-file".into()];
        ok("sudo runs the same script with every answer as a parameter", args.len() == want_head.len() + 1 && args[..want_head.len()] == want_head);
        ok("the secrets went in a file of NAME=value lines", std::fs::read_to_string(rec.join("env")).unwrap() == "CRM_TOKEN=tok-one-2026\nCOOKIE_KEY=ck=two\n");
        ok("that only its owner could read", std::fs::read_to_string(rec.join("mode")).unwrap().starts_with("-rw-------"));
        ok("and it is gone once the script ended", std::fs::read_dir(&envs).unwrap().next().is_none());

        // No at the confirmation: nothing is called.
        std::fs::remove_file(rec.join("args")).unwrap();
        let mut p = Pty::spawn(&script, &w, &path_env, &envs);
        for (q, a) in [("q_nginx", nginx.display().to_string()), ("q_install", String::new()), ("q_server", String::new()), ("q_cert", cert.display().to_string()), ("q_key", key.display().to_string())] {
            p.wait_for(&m(q), 1);
            p.answer(&a);
        }
        for name in ["CRM_TOKEN", "COOKIE_KEY"] {
            p.wait_for(&super::super::with_slots(&m("q_secret"), |_| name.into()), 1);
            p.answer("v");
        }
        p.wait_for(&m("q_confirm"), 1);
        p.answer("n");
        let (code, out) = p.finish();
        let mut ok = |what: &str, cond: bool| {
            assert!(cond, "{what}\n--- output ---\n{out}");
            checks += 1;
        };
        ok("no: exit 1 and it says nothing was changed", code == 1 && out.contains(&m("q_cancel")));
        ok("no: sudo was not called", !rec.join("args").exists());
        ok("no: the secrets file is gone too", std::fs::read_dir(&envs).unwrap().next().is_none());

        // Spec 127 R5: a phone's application calls one server. Another name is asked about: no asks for the name again,
        // yes goes to sudo as a parameter.
        let mut i = sample(TargetOs::Linux, Lang::En, true, true);
        i.serves = super::super::Serves::Mobile;
        i.backend.as_mut().unwrap().required_secrets.clear();
        std::fs::write(&script, i.script()).unwrap();
        let q_server = super::super::msg_for("q_server", i.serves, Lang::En);
        let mut p = Pty::spawn(&script, &w, &path_env, &envs);
        p.wait_for(&m("q_nginx"), 1);
        p.answer(&nginx.display().to_string());
        p.wait_for(&m("q_install"), 1);
        p.answer("");
        p.wait_for(&format!("{q_server} [oficina.example.com]: "), 1);
        p.answer("backup.example.com");
        p.wait_for(&m("q_other"), 1);
        p.answer("");
        p.wait_for(&format!("{q_server} [oficina.example.com]: "), 2);
        p.answer("backup.example.com");
        p.wait_for(&m("q_other"), 2);
        p.answer("y");
        p.wait_for(&m("q_cert"), 1);
        p.answer(&cert.display().to_string());
        p.wait_for(&m("q_key"), 1);
        p.answer(&key.display().to_string());
        p.wait_for(&m("q_confirm"), 1);
        p.answer("");
        let (code, out) = p.finish();
        let args = std::fs::read_to_string(rec.join("args")).expect("sudo was called");
        let mut ok = |what: &str, cond: bool| {
            assert!(cond, "{what}\n--- output ---\n{out}");
            checks += 1;
        };
        ok("another server: the warning names both", out.contains(&super::super::with_slots(&m("w_other"), |n| ["backup.example.com", "oficina.example.com"][n].to_owned())));
        ok("another server: the yes goes to sudo with the name", code == 7 && args.contains("--server-name\nbackup.example.com\n--other-server\n"));
        println!("install.sh questions in a pseudo-terminal: {checks} checks, 0 failed, two runs, {} ms", started.elapsed().as_millis());
    }

    /// Spec 118 R5, R9: the file a person double-clicks on macOS starts the script beside it and keeps the window open.
    #[cfg(unix)]
    #[test]
    fn the_macos_launcher_runs_the_script_beside_it_and_waits() {
        for lang in Lang::ALL {
            let i = sample(TargetOs::MacOs, lang, true, true);
            let (name, text) = i.launcher().expect("macOS has a launcher");
            assert_eq!(name, "PowerOficina-install.command");
            bash_n(&text).unwrap_or_else(|e| panic!("{lang:?}: {e}"));
            assert!(text.starts_with("#!/bin/bash\n") && text.contains("cd \"$(dirname \"$0\")\"") && text.contains("bash ./'PowerOficina-install.sh'"));
            assert!(text.contains(super::super::msg("q_close", lang)) && text.contains("read -r _"));
        }
        assert!(sample(TargetOs::Linux, Lang::En, true, true).launcher().is_none(), "Linux has no launcher: the README gives the command");
    }
}
