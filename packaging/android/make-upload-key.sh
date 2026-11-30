#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 1 ]]; then
    printf 'Usage: %s /private/path/glassmail-upload.p12\n' "$0" >&2
    exit 2
fi

keystore=$1
case "$keystore" in
    /*) ;;
    *) printf 'Use an absolute path outside the repository.\n' >&2; exit 2 ;;
esac
keystore_dir=$(cd -- "$(dirname -- "$keystore")" && pwd -P)
repo_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd -P)
case "$keystore_dir/" in
    "$repo_dir/"*) printf 'Keep the keystore outside this checkout.\n' >&2; exit 2 ;;
esac
if [[ -e "$keystore" || -L "$keystore" ]]; then
    printf 'Keystore already exists: %s\n' "$keystore" >&2
    exit 1
fi

umask 077
keytool_cmd=keytool
if [[ -n ${JAVA_HOME:-} ]]; then
    keytool_cmd="$JAVA_HOME/bin/keytool"
fi
"$keytool_cmd" -genkeypair -storetype PKCS12 -keystore "$keystore" \
    -alias glassmail-upload -keyalg RSA -keysize 2048 -validity 10000

printf '\nBack up %s and record the password and alias (glassmail-upload) in a password manager.\n' "$keystore"
printf 'Use the same password for GLASSMAIL_KEYSTORE_PASSWORD and GLASSMAIL_KEY_PASSWORD with PKCS12.\n'
