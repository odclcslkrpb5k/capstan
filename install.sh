#!/usr/bin/env bash
# Installs the latest release of Capstan into ~/.local, without root, or brings it up to date:
#
#   curl -fsSL https://raw.githubusercontent.com/odclcslkrpb5k/capstan/main/install.sh | bash
#   ... | bash -s -- --prefix DIR     elsewhere
#   ... | bash -s -- --uninstall      takes away what it put there
#
# CAPSTAN_VERSION is the name of another release than the latest, and CAPSTAN_FROM a folder that has the files already.
#
# All of it is in main, which the last line calls: of a script that came only in part nothing is run.
{
set -euo pipefail
shopt -s inherit_errexit

main() {
  local repo=odclcslkrpb5k/capstan name=capstan-x86_64-linux
  local version=${CAPSTAN_VERSION:-} from=${CAPSTAN_FROM:-} base file
  die() { printf 'capstan: %s\n' "$*" >&2; exit 1; }

  [[ $(uname -sm) == "Linux x86_64" ]] || die "releases are for Linux on x86_64, and this is $(uname -sm)"
  [[ -z $version || $version =~ ^[0-9a-f]{12}$ ]] || die "a release is named by 12 digits of its commit, and not: $version"
  folder=$(mktemp -d)
  trap 'rm -rf "$folder"' EXIT
  if [[ -n $from ]]; then
    cp "$from/$name.tar.gz" "$from/SHA256SUMS" "$folder/"
  else
    command -v curl >/dev/null || die "it needs curl"
    base=https://github.com/$repo/releases/latest/download
    [[ -z $version ]] || base=https://github.com/$repo/releases/download/$version
    for file in SHA256SUMS "$name.tar.gz"; do
      printf 'downloading %s\n' "$file"
      # One that does not connect in 10 seconds, or stands still for 15, is given up.
      curl -fsSL --proto '=https' --tlsv1.2 --connect-timeout 10 --speed-limit 1000 --speed-time 15 -o "$folder/$file" "$base/$file" ||
        die "$base/$file cannot be had. Nothing was changed"
    done
  fi
  # That it came whole. The sums are from the same place, so they are no help against somebody who has that.
  (cd "$folder" && sha256sum --quiet --strict -c SHA256SUMS) || die "the download is damaged. Nothing was changed"
  tar -C "$folder" -xzf "$folder/$name.tar.gz"
  CAPSTAN_PREBUILT=programs "$folder/$name/tools/install" "$@"
}

main "$@"
exit
}
