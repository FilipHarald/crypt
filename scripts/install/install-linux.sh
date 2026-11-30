#!/bin/sh
# Install the unsigned Linux release for the current user.
set -eu

die() { printf '%s\n' "$*" >&2; exit 1; }
mode=install
case $#:${1:-} in 0:) ;; 1:--uninstall) mode=uninstall ;; *) die 'Usage: install-linux.sh [--uninstall]' ;; esac
case $(uname -sm) in
    'Linux x86_64') arch=x64 ;;
    'Linux aarch64') arch=arm64 ;;
    *) die 'Crypt runs on x86_64 and arm64 Linux.' ;;
esac

data=${XDG_DATA_HOME:-$HOME/.local/share}
config=${XDG_CONFIG_HOME:-$HOME/.config}
bin=$HOME/.local/bin
root=$data/crypt
app=$root/app
id=ly.anoma.inbox
profile=$data/$id/profile
gui=$app/usr/bin/inbox
ctl=$app/usr/bin/inboxctl
menu=$data/applications/$id.desktop
icon=$data/icons/hicolor/512x512/apps/$id.png
unit=$config/systemd/user/$id.service
autostart=$config/autostart/$id.service.desktop
mark='# Installed by the Crypt per-user installer.'
for dir in "$HOME" "$data" "$config"; do
    case $dir in /*) ;; *) die "Expected an absolute path: $dir" ;; esac
    if printf '%s' "$dir" | LC_ALL=C grep -q '[[:cntrl:]]' || [ "$(printf '%s' "$dir" | wc -l)" -ne 0 ]; then
        die 'The install path contains a control character.'
    fi
done

# Lock the parent: it survives uninstall. The detached service must not inherit the lock.
mkdir -p "$data"
exec 9<"$data"
flock -x 9
[ ! -L "$root" ] || die "Unknown install at $root"
old=$(readlink "$app" || :)
case "$old" in
    .app.????????)
        case "$old" in */*) die "Unknown install at $app" ;; esac
        if [ -L "$root/$old" ] || ! grep -Fqx "$mark" "$app/menu" 2>/dev/null; then
            die "Unknown install at $app"
        fi ;;
    '') [ ! -e "$app" ] || die "Unknown install at $app" ;;
    *) die "Unknown install at $app" ;;
esac
if [ "$mode" = uninstall ] && [ -z "$old" ]; then
    printf "Crypt isn't installed here. Your mail stays in %s\n" "$profile"
    exit 0
fi
check_link() {
    if [ -e "$1" ] || [ -L "$1" ]; then
        [ "$(readlink "$1" || :)" = "$2" ] || die "Another install owns $1; leaving it alone."
    fi
}
link() { [ -L "$2" ] || ln -s "$1" "$2"; }
check_link "$bin/inbox" "$gui"
check_link "$bin/inboxctl" "$ctl"
check_link "$icon" "$app/usr/share/icons/hicolor/512x512/apps/$id.png"
for entry in "$menu" "$unit" "$autostart"; do
    if [ -e "$entry" ] || [ -L "$entry" ]; then
        if [ ! -f "$entry" ] || [ -L "$entry" ] || ! grep -Fqx "$mark" "$entry"; then
            die "Another install owns $entry; leaving it alone."
        fi
    fi
done
manager=no
if systemctl --user show-environment >/dev/null 2>&1; then manager=yes; fi
# An upgrade stops the old service with the new download's inboxctl, never a program already on
# disk; uninstall has only the installed one.
stop() {
    stopper=${1:-$ctl}
    if [ -x "$stopper" ]; then "$stopper" --profile "$profile" service stop >/dev/null; fi
    if [ -f "$unit" ] && [ "$manager" = yes ]; then
        systemctl --user disable --now --quiet "$id.service"
    fi
}
refresh_menu() {
    if command -v update-desktop-database >/dev/null; then
        update-desktop-database -q "$data/applications" || :
    fi
}
if [ "$mode" = uninstall ]; then
    stop
    rm -f "$bin/inbox" "$bin/inboxctl" "$icon" "$menu" "$autostart" "$unit" \
        "$config/systemd/user/default.target.wants/$id.service" "$app"
    if [ "$manager" = yes ]; then systemctl --user daemon-reload; fi
    rm -rf -- "${root:?}/${old:?}"
    rmdir "$root" 2>/dev/null || :
    refresh_menu
    printf 'Crypt and its background service are uninstalled.\nYour mail stays in %s\n' "$profile"
    exit 0
fi

from=${CRYPT_FROM:-https://github.com/anomalyco/crypt/releases/latest/download}
fetch() {
    case $from in
        https://*) curl -fsSL --proto '=https' --proto-redir '=https' --connect-timeout 15 --max-time 300 -o "$2" "${from%/}/$1" ;;
        *://*) die 'CRYPT_FROM must be a folder or an https URL.' ;;
        *) cp -- "$from/$1" "$2" ;;
    esac
}
mkdir -p "$root"
stage=$(mktemp -d "$root/.app.XXXXXXXX")
release=${stage##*/}
cleanup() {
    if [ "$(readlink "$app" || :)" != "$release" ]; then rm -rf -- "$stage"; fi
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
name=Crypt-linux-$arch.tar.gz
fetch SHA256SUMS "$stage/SHA256SUMS"
fetch "$name" "$stage/$name"
hash=$(awk -v name="$name" '$2 == name { print $1 }' "$stage/SHA256SUMS")
[ "${#hash}" -eq 64 ] || die "Missing or ambiguous SHA-256 for $name."
case $hash in *[!a-fA-F0-9]*) die "Invalid SHA-256 for $name." ;; esac
(cd "$stage" && printf '%s  %s\n' "$hash" "$name" | sha256sum --check --status) || die "SHA-256 mismatch for $name."
desktop=usr/share/applications/$id.desktop
png=usr/share/icons/hicolor/512x512/apps/$id.png
tar -xzf "$stage/$name" -C "$stage" --strip-components=1 --no-same-owner \
    inbox/usr/bin/inbox inbox/usr/bin/inboxctl "inbox/$desktop" "inbox/$png"
rm "$stage/$name" "$stage/SHA256SUMS"
"$stage/usr/bin/inbox" --version >/dev/null

# Desktop files decode backslashes twice (string value, then quoted Exec argument).
desktop_exe=$(printf '%s' "$gui" | sed 's/\\/\\\\\\\\/g; s/["`$]/\\\\&/g; s/%/%%/g')
unit_exe=$(printf '%s' "$gui" | sed 's/[\\"]/\\&/g; s/%/%%/g; s/\$/$$/g')
{
    printf '%s\n' "$mark"
    while IFS= read -r line; do
        case $line in Exec=*) printf 'Exec="%s" %%u\n' "$desktop_exe" ;; *) printf '%s\n' "$line" ;; esac
    done < "$stage/$desktop"
} > "$stage/menu"
if [ "$manager" = yes ]; then
    # A running user manager does not inherit this shell's XDG_DATA_HOME.
    unit_data=$(printf '%s' "$data" | sed 's/[\\"]/\\&/g; s/%/%%/g')
    cat > "$stage/service" <<UNIT
$mark
[Unit]
Description=Crypt background service
[Service]
Environment="XDG_DATA_HOME=$unit_data"
ExecStart="$unit_exe" --serve
[Install]
WantedBy=default.target
UNIT
else
    cat > "$stage/service" <<AUTOSTART
$mark
[Desktop Entry]
Type=Application
Name=Crypt background service
Exec="$desktop_exe" --serve
NoDisplay=true
Terminal=false
AUTOSTART
fi

mkdir -p "$bin" "$(dirname "$menu")" "$(dirname "$icon")"
if [ -n "$old" ]; then stop "$stage/usr/bin/inboxctl"; fi
ln -s "$release" "$stage/switch"
mv -Tf "$stage/switch" "$app"
link "$gui" "$bin/inbox"
link "$ctl" "$bin/inboxctl"
link "$app/$png" "$icon"
install -m 644 "$app/menu" "$menu"
refresh_menu
if [ "$manager" = yes ]; then
    mkdir -p "$(dirname "$unit")"
    install -m 644 "$app/service" "$unit"
    systemctl --user daemon-reload
    systemctl --user enable --now --quiet "$id.service"
    rm -f "$autostart"
    registration='systemd user unit'
else
    mkdir -p "$(dirname "$autostart")"
    install -m 644 "$app/service" "$autostart"
    rm -f "$unit" "$config/systemd/user/default.target.wants/$id.service"
    nohup setsid "$gui" --serve 9<&- </dev/null >/dev/null 2>&1 &
    registration='desktop autostart'
fi
if [ -n "$old" ]; then rm -rf -- "${root:?}/${old:?}"; fi
i=0
until "$ctl" --profile "$profile" service status 2>/dev/null | grep -q '^running pid='; do
    i=$((i + 1))
    [ "$i" -lt 50 ] || die "Crypt is installed, but its background service didn't answer. Its log is $profile/service.log"
    sleep 0.2
done
printf 'Crypt is installed in %s.\nIts background service is running and starts at login (%s).\n' "$app" "$registration"
if ! { ldconfig -p 2>/dev/null || :; } | grep -q 'libvulkan\.so\.1'; then
    printf '%s\n' 'To draw its window Crypt needs Vulkan: install libvulkan1 and mesa-vulkan-drivers (Fedora: vulkan-loader and mesa-vulkan-drivers).'
fi
