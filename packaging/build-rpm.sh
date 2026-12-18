#!/usr/bin/env bash
set -Eeuo pipefail

root_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
spec_path="$root_dir/packaging/fedora-offline-dictation.spec"

for command in cargo rpmbuild rpmspec rpm tar sha256sum; do
    if ! command -v "$command" >/dev/null 2>&1; then
        printf 'Required build command is missing: %s\n' "$command" >&2
        exit 1
    fi
done

read -r package_name package_version < <(
    rpmspec -q --qf '%{NAME} %{VERSION}\n' "$spec_path"
)
cargo_version="$(awk '$1 == "version" && $2 == "=" { gsub(/"/, "", $3); print $3; exit }' "$root_dir/Cargo.toml")"

if [[ -z "$package_name" || -z "$package_version" ]]; then
    printf 'Could not read the package name and version from the RPM spec.\n' >&2
    exit 1
fi

if [[ "$cargo_version" != "$package_version" ]]; then
    printf 'Cargo.toml version (%s) does not match RPM version (%s).\n' \
        "$cargo_version" "$package_version" >&2
    exit 1
fi

if [[ -n "${GITHUB_REF_NAME:-}" && "${GITHUB_REF_NAME#v}" != "$package_version" ]]; then
    printf 'Release tag %s does not match package version %s.\n' \
        "$GITHUB_REF_NAME" "$package_version" >&2
    exit 1
fi

top_dir="$(mktemp -d "$root_dir/target/rpmbuild-${package_version}.XXXXXX")"
mkdir -p "$top_dir"/{BUILD,BUILDROOT,RPMS,SOURCES,SPECS,SRPMS}
cp -- "$spec_path" "$top_dir/SPECS/"

source_dir="$top_dir/source/${package_name}-${package_version}"
mkdir -p "$source_dir/.cargo"
tar \
    --exclude='./.git' \
    --exclude='./.idea' \
    --exclude='./.junie' \
    --exclude='./.cargo' \
    --exclude='./dist' \
    --exclude='./target' \
    --exclude='./vendor' \
    -cf - -C "$root_dir" . \
    | tar -xf - -C "$source_dir"

(
    cd "$source_dir"
    cargo vendor --locked vendor > .cargo/config.toml
)

tar \
    --transform="s,^\./,${package_name}-${package_version}/," \
    -czf "$top_dir/SOURCES/${package_name}-${package_version}.tar.gz" \
    -C "$source_dir" .

CARGO_TARGET_DIR="$root_dir/target" rpmbuild \
    --define "_topdir $top_dir" \
    -ba "$top_dir/SPECS/$(basename "$spec_path")"

architecture="$(rpm --eval '%{_arch}')"
shopt -s nullglob
binary_rpms=("$top_dir/RPMS/$architecture/${package_name}-${package_version}-"*".$architecture.rpm")
source_rpms=("$top_dir/SRPMS/${package_name}-${package_version}-"*.src.rpm)
if [[ "${#binary_rpms[@]}" -ne 1 || "${#source_rpms[@]}" -ne 1 ]]; then
    printf 'Expected one binary RPM and one source RPM; found %s and %s.\n' \
        "${#binary_rpms[@]}" "${#source_rpms[@]}" >&2
    exit 1
fi

mkdir -p "$root_dir/dist"
cp -- "${binary_rpms[0]}" "${source_rpms[0]}" "$root_dir/dist/"
(
    cd "$root_dir/dist"
    sha256sum -- *.rpm > SHA256SUMS
)

printf 'RPM artifacts and SHA256SUMS are available in %s/dist\n' "$root_dir"