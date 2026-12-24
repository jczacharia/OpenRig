#!/bin/sh
#
# Update bundles of the images just built (RAUC, signed with the update key,
# see post-build.sh), from a post-image script:
#
#   make-bundle.sh <compatible> [<image>=<slot class>...]
#
# update.raucb holds the whole system (the images given), app.raucb only the
# app and its bundled plugins: pedalboard-update installs it on the data
# partition, for a system with the same OS_ID (/etc/pedalboard-release,
# docs/OS.md "Updates"). Without images, only app.raucb is made (the
# pedalboard-app target of package/pedalboard/pedalboard.mk).

set -eu

COMMON_DIR=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=update-keys.sh
. "$COMMON_DIR/update-keys.sh"
compatible=$1
shift

release() {
	sed -n "s/^$1=\"\\(.*\\)\"/\\1/p" "$TARGET_DIR/etc/pedalboard-release"
}
work="$BUILD_DIR/bundle.tmp"
rm -rf "$work"
mkdir -p "$work"

# The whole system
if [ $# -gt 0 ]; then
	version=$(release VERSION)
	{
		printf '[update]\ncompatible=%s\nversion=%s\n\n[bundle]\nformat=verity\n' \
			"$compatible" "$version"
		for spec in "$@"; do
			file=${spec%%=*}
			cp "$BINARIES_DIR/$file" "$work/$file"
			printf '\n[image.%s]\nfilename=%s\n' "${spec#*=}" "$file"
		done
	} >"$work/manifest.raucm"

	bundle="$BINARIES_DIR/update.raucb"
	rm -f "$bundle"
	"$HOST_DIR/bin/rauc" bundle --cert="$UPDATE_CERT" --key="$UPDATE_KEY" \
		--mksquashfs-args="-comp xz" "$work" "$bundle"
	rm -rf "$work"
	echo "Update bundle: $bundle ($version)"
fi

# The app alone: its binary, the MS-4 bridge, the plugins bundled with it (OpenRig FX, in
# lv2 beside the binary: the app finds them there) and the system it was
# built for. The slot class "app" matches no slot, so `rauc install`
# refuses this bundle.
mkdir -p "$work/app"
cp "$TARGET_DIR/usr/bin/pedalboard" "$TARGET_DIR/usr/bin/pedalboard-ms4" "$work/app/"
cp -R "$TARGET_DIR/usr/lib/pedalboard/lv2" "$work/app/lv2"
app_version=$(release APP_VERSION)
# Builds of the app alone share the image's version: tell them apart, or one
# replaces the app it should roll back to in /data/app/<version>
[ $# -gt 0 ] || app_version="$app_version+$(date +%Y%m%d%H%M%S)"
echo "$app_version" >"$work/app/version"
release OS_ID >"$work/app/os-id"
tar -C "$work/app" --owner=0 --group=0 -cf "$work/app.tar" pedalboard pedalboard-ms4 lv2 version os-id
rm -rf "$work/app"
printf '[update]\ncompatible=%s\nversion=%s\n\n[bundle]\nformat=verity\n\n[image.app]\nfilename=app.tar\n' \
	"$compatible" "$app_version" >"$work/manifest.raucm"
bundle="$BINARIES_DIR/app.raucb"
rm -f "$bundle"
"$HOST_DIR/bin/rauc" bundle --cert="$UPDATE_CERT" --key="$UPDATE_KEY" \
	--mksquashfs-args="-comp xz" "$work" "$bundle"
rm -rf "$work"
echo "App update bundle: $bundle ($app_version)"
