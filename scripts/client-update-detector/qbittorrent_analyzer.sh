#!/bin/bash

set -euo pipefail

readonly SCRIPT_NAME="qbt_analyzer"
readonly TEMP_DIR="${TMPDIR:-/tmp}/${SCRIPT_NAME}_$$"
readonly CACHE_DIR="${HOME}/.cache/${SCRIPT_NAME}"
readonly LOG_LEVEL="${LOG_LEVEL:-INFO}"

readonly RED='\033[0;31m'
readonly GREEN='\033[0;32m'
readonly YELLOW='\033[1;33m'
readonly BLUE='\033[0;34m'
readonly NC='\033[0m'

VERBOSE=false
FORCE_DOWNLOAD=false
OUTPUT_FORMAT="text"
MAJOR_VERSION=""
USE_CACHE=true

cleanup() {
    if [[ -d "$TEMP_DIR" ]]; then
        rm -rf "$TEMP_DIR"
    fi
}

trap cleanup EXIT

log() {
    local level="$1"
    shift
    local timestamp=$(date '+%Y-%m-%d %H:%M:%S')
    echo -e "[${timestamp}] [${level}] $*" >&2
}

info() { log "INFO" "$@"; }
warn() { log "WARN" "$@"; }
error() { log "ERROR" "$@"; }

error_exit() {
    error "$@"
    exit 1
}

check_dependencies() {
    local deps=("curl" "jq" "tar" "grep" "cut" "head" "tr")
    local missing=()
    
    for dep in "${deps[@]}"; do
        if ! command -v "$dep" >/dev/null 2>&1; then
            missing+=("$dep")
        fi
    done
    
    if [[ ${#missing[@]} -gt 0 ]]; then
        error_exit "Missing required dependencies: ${missing[*]}"
    fi
}

setup_cache() {
    if [[ ! -d "$CACHE_DIR" ]]; then
        mkdir -p "$CACHE_DIR"
    fi
}

clear_cache() {
    if [[ -d "$CACHE_DIR" ]]; then
        local cache_size
        cache_size=$(du -sh "$CACHE_DIR" 2>/dev/null | cut -f1)
        local file_count
        file_count=$(find "$CACHE_DIR" -name "*.tar.gz" 2>/dev/null | wc -l)
        
        info "Found cache directory: $CACHE_DIR"
        info "Cache size: ${cache_size:-0B}"
        info "Cached files: ${file_count:-0}"
        
        if [[ ${file_count:-0} -gt 0 ]]; then
            info "Clearing cache..."
            rm -rf "$CACHE_DIR"/*
            info "Cache cleared successfully!"
        else
            info "Cache is already empty."
        fi
    else
        info "No cache directory found at: $CACHE_DIR"
    fi
}

get_github_api_url() {
    # First page only (30 newest tags): older sources cannot be analysed here.
    echo "https://api.github.com/repos/qbittorrent/qBittorrent/tags"
}

is_version_number() {
    local input="$1"
    [[ "$input" =~ ^(v|release-)?[0-9]+(\.[0-9]+)?(\.[0-9]+)?([a-z]+[0-9]*)?$ ]]
}

normalize_version() {
    local input="$1"
    echo "$input" | sed -E 's/^(v|release-)//'
}

user_wants_prereleases() {
    local input="$1"
    [[ "$input" =~ (rc|beta|alpha) ]]
}

get_url_for_version() {
    local target_version="$1"
    local releases
    releases=$(get_releases)
    
    target_version=$(normalize_version "$target_version")
    
    info "Looking for version: $target_version"
    
    local found_url=""
    while IFS= read -r line; do
        local tag_name url version
        tag_name=$(echo "$line" | jq -r '.name')
        url=$(echo "$line" | jq -r '.tarball_url')
        
        version=$(echo "$tag_name" | sed 's/^release-//')
        
        if [[ "$version" == "$target_version" ]]; then
            found_url="$url"
            break
        fi
    done < <(echo "$releases" | jq -c '.[]')
    
    if [[ -n "$found_url" ]]; then
        info "Found exact match: release-$target_version"
        echo "$found_url"
        return 0
    fi
    
    local suggestions=()
    local wants_prereleases
    wants_prereleases=$(user_wants_prereleases "$1")
    
    while IFS= read -r line; do
        local tag_name
        tag_name=$(echo "$line" | jq -r '.name')
        version=$(echo "$tag_name" | sed 's/^release-//')
        
        if [[ "$version" =~ ^${target_version} ]]; then
            if [[ "$wants_prereleases" == true ]]; then
                if [[ "$tag_name" =~ (rc|beta|alpha) ]]; then
                    suggestions=("$version" "${suggestions[@]}")
                else
                    suggestions+=("$version")
                fi
            else
                if [[ ! "$tag_name" =~ (rc|beta|alpha) ]]; then
                    suggestions+=("$version")
                fi
            fi
        fi
    done < <(echo "$releases" | jq -c '.[]')
    
    if [[ ${#suggestions[@]} -eq 0 ]] && [[ "$wants_prereleases" == false ]]; then
        while IFS= read -r line; do
            local tag_name
            tag_name=$(echo "$line" | jq -r '.name')
            version=$(echo "$tag_name" | sed 's/^release-//')
            
            if [[ "$version" =~ ^${target_version} ]]; then
                suggestions+=("$version")
            fi
        done < <(echo "$releases" | jq -c '.[]')
    fi
    
    if [[ ${#suggestions[@]} -gt 0 ]]; then
        error "Version $target_version not found. Did you mean one of these?"
        for suggestion in "${suggestions[@]:0:5}"; do
            error "  - $suggestion"
        done
    else
        error "Version $target_version not found. Use --list-releases to see available versions."
    fi
    
    return 1
}

find_release_by_version() {
    local target_version="$1"
    get_url_for_version "$target_version"
}

is_tarball_url() {
    local url="$1"
    [[ "$url" =~ ^https://.*/(tarball|archive)/ ]]
}

extract_version_from_url() {
    local url="$1"
    
    local version=""
    if [[ "$url" =~ /tarball/refs/tags/release-([0-9]+\.[0-9]+\.[0-9]+) ]]; then
        version="${BASH_REMATCH[1]}"
    elif [[ "$url" =~ /archive/refs/tags/release-([0-9]+\.[0-9]+\.[0-9]+) ]]; then
        version="${BASH_REMATCH[1]}"
    elif [[ "$url" =~ release-([0-9]+\.[0-9]+\.[0-9]+) ]]; then
        version="${BASH_REMATCH[1]}"
    fi
    
    echo "$version"
}

get_releases() {
    local api_url
    api_url=$(get_github_api_url)
    
    info "Fetching releases from GitHub API..."
    local auth=()
    if [[ -n "${GITHUB_TOKEN:-}" ]]; then
        auth=(-H "Authorization: Bearer ${GITHUB_TOKEN}")
    fi
    curl -fsS ${auth[@]+"${auth[@]}"} "$api_url" || error_exit "Failed to fetch releases from GitHub API"
}

is_stable_release() {
    local tag_name="$1"
    
    if [[ "$tag_name" =~ (alpha|beta|rc|dev|pre|test) ]]; then
        return 1
    fi
    
    if [[ ! "$tag_name" =~ ^release-[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
        return 1
    fi
    
    return 0
}

# Succeeds when ver1 > ver2.
version_compare() {
    local ver1="$1"
    local ver2="$2"
    
    IFS='.' read -ra v1_parts <<< "$ver1"
    IFS='.' read -ra v2_parts <<< "$ver2"
    
    local max_parts=${#v1_parts[@]}
    if [[ ${#v2_parts[@]} -gt $max_parts ]]; then
        max_parts=${#v2_parts[@]}
    fi
    
    for ((i=0; i<max_parts; i++)); do
        local part1="${v1_parts[i]:-0}"
        local part2="${v2_parts[i]:-0}"
        
        if [[ $part1 -gt $part2 ]]; then
            return 0
        elif [[ $part1 -lt $part2 ]]; then
            return 1
        fi
    done
    
    return 1
}

get_latest_stable_release_url() {
    local releases
    releases=$(get_releases)
    
    local latest_version=""
    local latest_url=""
    
    info "Looking for latest stable release..."
    
    while IFS= read -r line; do
        local tag_name url version
        tag_name=$(echo "$line" | jq -r '.name')
        url=$(echo "$line" | jq -r '.tarball_url')
        
        if is_stable_release "$tag_name"; then
            version=$(echo "$tag_name" | sed 's/^release-//')
            
            if [[ -z "$latest_version" ]] || version_compare "$version" "$latest_version"; then
                latest_version="$version"
                latest_url="$url"
            fi
        fi
    done < <(echo "$releases" | jq -c '.[]')
    
    if [[ -z "$latest_url" ]]; then
        error_exit "No stable releases found"
    fi
    
    info "Latest stable release: v$latest_version"
    echo "$latest_url"
}

get_latest_release_url() {
    local releases
    releases=$(get_releases)
    
    echo "$releases" | jq -r '.[0].tarball_url'
}

list_releases() {
    local releases
    releases=$(get_releases)
    
    echo "Available qBittorrent releases:"
    echo "================================"
    
    echo "$releases" | jq -r '.[] | "\(.name) - \(.tarball_url)"' | head -20
}

find_release_by_major_version() {
    local major_version="$1"
    local releases
    releases=$(get_releases)
    
    info "Looking for latest release in v$major_version.x series..."
    
    local found_version=""
    local found_url=""
    
    while IFS= read -r line; do
        local tag_name url version
        tag_name=$(echo "$line" | jq -r '.name')
        url=$(echo "$line" | jq -r '.tarball_url')
        
        if [[ "$tag_name" =~ ^release-${major_version}\.[0-9]+\.[0-9]+$ ]]; then
            if is_stable_release "$tag_name"; then
                version=$(echo "$tag_name" | sed 's/^release-//')
                
                if [[ -z "$found_version" ]] || version_compare "$version" "$found_version"; then
                    found_version="$version"
                    found_url="$url"
                fi
            fi
        fi
    done < <(echo "$releases" | jq -c '.[]')
    
    if [[ -z "$found_url" ]]; then
        error_exit "No stable releases found for v$major_version.x"
    fi
    
    info "Found: v$found_version"
    echo "$found_url"
}

download_and_extract() {
    local url="$1"
    local version="${2:-}"
    local cache_key
    cache_key=$(echo "$url" | sha256sum | cut -d' ' -f1)
    local cache_file="$CACHE_DIR/$cache_key.tar.gz"
    
    mkdir -p "$TEMP_DIR"
    
    if [[ "$USE_CACHE" == true ]] && [[ -f "$cache_file" ]] && [[ "$FORCE_DOWNLOAD" == false ]]; then
        info "Using cached download..."
        cp "$cache_file" "$TEMP_DIR/source.tar.gz"
    else
        info "Downloading source code from: $url"
        curl -L -o "$TEMP_DIR/source.tar.gz" "$url" || error_exit "Failed to download source"
        
        if [[ "$USE_CACHE" == true ]]; then
            cp "$TEMP_DIR/source.tar.gz" "$cache_file"
        fi
    fi
    
    info "Extracting source code..."
    cd "$TEMP_DIR"
    tar -xzf source.tar.gz || error_exit "Failed to extract source"
    
    local source_dir
    source_dir=$(find . -maxdepth 1 -type d -name "qbittorrent-*" | head -1)
    
    if [[ -z "$source_dir" ]]; then
        error_exit "Could not find extracted source directory"
    fi
    
    echo "$TEMP_DIR/$source_dir"
}

version_to_char() {
    local version="$1"
    printf "\\$(printf '%03o' "$version")"
}

libtorrent__compute_peer_id_prefix() {
    local major="$1"
    local minor="$2"
    local patch="$3"
    
    # Decimal digits: 5.0.4 -> -qB5040-.
    echo "-qB${major}${minor}${patch}0-"
}

libtorrent_get_key_format() {
    local major="$1"
    local minor="$2"
    
    if [[ $major -gt 4 ]] || [[ $major -eq 4 && $minor -ge 4 ]]; then
        echo "hex"
    else
        echo "dec"
    fi
}

extract_version_info() {
    local source_dir="$1"
    local version_file="$source_dir/src/base/version.h.in"
    
    if [[ ! -f "$version_file" ]]; then
        error_exit "Version file not found: $version_file"
    fi
    
    info "Extracting version information..."
    
    local major minor patch
    major=$(grep -E "^#define QBT_VERSION_MAJOR" "$version_file" | cut -d' ' -f3)
    minor=$(grep -E "^#define QBT_VERSION_MINOR" "$version_file" | cut -d' ' -f3)
    patch=$(grep -E "^#define QBT_VERSION_BUGFIX" "$version_file" | cut -d' ' -f3)
    
    if [[ -z "$major" ]] || [[ -z "$minor" ]] || [[ -z "$patch" ]]; then
        error_exit "Failed to extract version numbers from $version_file"
    fi
    
    echo "$major.$minor.$patch"
}

extract_protocol_info() {
    local source_dir="$1"
    local version="$2"
    
    local session_file=""
    if [[ -f "$source_dir/src/base/bittorrent/sessionimpl.cpp" ]]; then
        session_file="$source_dir/src/base/bittorrent/sessionimpl.cpp"
        info "Using session file: sessionimpl.cpp (v5.x+ format)"
    elif [[ -f "$source_dir/src/base/bittorrent/session.cpp" ]]; then
        session_file="$source_dir/src/base/bittorrent/session.cpp"
        info "Using session file: session.cpp (v4.x format)"
    else
        error_exit "Session file not found in either location:
  - $source_dir/src/base/bittorrent/sessionimpl.cpp (v5.x+)
  - $source_dir/src/base/bittorrent/session.cpp (v4.x)"
    fi
    
    info "Extracting protocol information from session file..."
    
    local user_agent_line
    user_agent_line=$(grep -E "(QBT_USER_AGENT|USER_AGENT)" "$session_file" | head -1 | tr -d ' ')
    
    if [[ -z "$user_agent_line" ]]; then
        error_exit "Could not find user-agent definition in $session_file"
    fi
    
    local peer_id_line
    peer_id_line=$(grep -E "PEER_ID" "$session_file" | head -1 | tr -d ' ')
    
    if [[ -z "$peer_id_line" ]]; then
        error_exit "Could not find peer-id definition in $session_file"
    fi
    
    local major minor patch
    IFS='.' read -ra version_parts <<< "$version"
    major="${version_parts[0]}"
    minor="${version_parts[1]}"
    patch="${version_parts[2]}"
    
    local peer_id_prefix
    peer_id_prefix=$(libtorrent__compute_peer_id_prefix "$major" "$minor" "$patch")
    
    local key_format
    key_format=$(libtorrent_get_key_format "$major" "$minor")
    
    jq -n \
        --arg version "$version" \
        --arg user_agent_pattern "$user_agent_line" \
        --arg peer_id_pattern "$peer_id_line" \
        --arg peer_id_prefix "$peer_id_prefix" \
        --arg key_format "$key_format" \
        --arg session_file_used "$(basename "$session_file")" \
        '{
            version: $version,
            user_agent_pattern: $user_agent_pattern,
            peer_id_pattern: $peer_id_pattern,
            peer_id_prefix: $peer_id_prefix,
            key_format: $key_format,
            session_file_used: $session_file_used
        }'
}

generate_client_config() {
    local version="$1"
    local peer_id_prefix="$2"
    
    # Single escaping: jq escapes it again for JSON.
    local peer_id_regex="${peer_id_prefix}[A-Za-z0-9_~\\(\\)\\!\\.\\*-]{12}"
    
    jq -n \
        --arg version "$version" \
        --arg peer_id_regex "$peer_id_regex" \
        '{
            keyGenerator: {
                algorithm: {
                    type: "HASH_NO_LEADING_ZERO",
                    length: 8
                },
                refreshOn: "TORRENT_PERSISTENT",
                keyCase: "upper"
            },
            peerIdGenerator: {
                algorithm: {
                    type: "REGEX",
                    pattern: $peer_id_regex
                },
                refreshOn: "NEVER",
                shouldUrlEncode: false
            },
            urlEncoder: {
                encodingExclusionPattern: "[A-Za-z0-9_~\\(\\)\\!\\.\\*-]",
                encodedHexCase: "lower"
            },
            query: "info_hash={infohash}&peer_id={peerid}&port={port}&uploaded={uploaded}&downloaded={downloaded}&left={left}&corrupt=0&key={key}&event={event}&numwant={numwant}&compact=1&no_peer_id=1&supportcrypto=1&redundant=0",
            numwant: 200,
            numwantOnStop: 0,
            requestHeaders: [
                { name: "User-Agent", value: ("qBittorrent/" + $version) },
                { name: "Accept-Encoding", value: "gzip" },
                { name: "Connection", value: "close" }
            ]
        }'
}

run_batch_update() {
    local clients_dir="$1"
    
    if [[ ! -d "$clients_dir" ]]; then
        error_exit "Directory not found: $clients_dir"
    fi
    
    info "Starting batch update for directory: $clients_dir"
    
    local existing_versions=()
    if ls "$clients_dir"/qbittorrent-*.client >/dev/null 2>&1; then
        while IFS= read -r file; do
            local version
            version=$(basename "$file" | sed 's/qbittorrent-\(.*\)\.client/\1/')
            existing_versions+=("$version")
        done < <(ls "$clients_dir"/qbittorrent-*.client)
        
        info "Found ${#existing_versions[@]} existing client files"
    else
        info "No existing client files found"
    fi
    
    local releases
    releases=$(get_releases)
    
    local all_stable_versions=()
    while IFS= read -r line; do
        local tag_name
        tag_name=$(echo "$line" | jq -r '.name')
        
        if is_stable_release "$tag_name"; then
            local version
            version=$(echo "$tag_name" | sed 's/^release-//')
            all_stable_versions+=("$version")
        fi
    done < <(echo "$releases" | jq -c '.[]')
    
    info "Found ${#all_stable_versions[@]} stable releases on GitHub"
    
    local missing_versions=()
    for version in "${all_stable_versions[@]}"; do
        local found=false
        for existing in "${existing_versions[@]}"; do
            if [[ "$version" == "$existing" ]]; then
                found=true
                break
            fi
        done
        
        if [[ "$found" == false ]]; then
            missing_versions+=("$version")
        fi
    done
    
    if [[ ${#missing_versions[@]} -eq 0 ]]; then
        info "No missing versions found. All stable releases are up to date!"
        return 0
    fi
    
    info "Found ${#missing_versions[@]} missing versions: ${missing_versions[*]}"
    
    local processed=0
    for version in "${missing_versions[@]}"; do
        info "Processing version: ${version}..."
        
        # Tested in the `if`: under `set -e`, a bare failing `url=$(...)` would abort the run.
        local url
        if ! url=$(find_release_by_version "$version"); then
            warn "Could not find URL for version $version, skipping..."
            continue
        fi
        
        local source_dir
        source_dir=$(download_and_extract "$url" "$version")
        
        local protocol_info_json
        protocol_info_json=$(extract_protocol_info "$source_dir" "$version")
        
        local peer_id_prefix
        peer_id_prefix=$(echo "$protocol_info_json" | jq -r '.peer_id_prefix')
        
        local output_file="${clients_dir}/qbittorrent-${version}.client"
        generate_client_config "$version" "$peer_id_prefix" > "$output_file"
        
        info "Generated: $(basename "$output_file")"
        processed=$((processed + 1))
        
        cleanup
    done
    
    info "Batch update complete! Processed $processed new client files."
}

format_output() {
    local format="$1"
    local data="$2"
    
    case "$format" in
        "json")
            echo "$data" | jq '.'
            ;;
        "csv")
            echo "version,user_agent_pattern,peer_id_pattern,peer_id_prefix,key_format,session_file"
            echo "$data" | jq -r '[.version, .user_agent_pattern, .peer_id_pattern, .peer_id_prefix, .key_format, .session_file_used] | @csv'
            ;;
        "text"|*)
            echo "$data" | jq -r '
"qBittorrent Analysis Results:
=============================
Version: " + .version + "
User-Agent Pattern: " + .user_agent_pattern + "
Peer-ID Pattern: " + .peer_id_pattern + "
Peer-ID Prefix: " + .peer_id_prefix + "
Key Format: " + .key_format + "
Session File Used: " + .session_file_used + "
"'
            ;;
    esac
}

usage() {
    cat << EOF
Usage: $0 [OPTIONS] [URL]

Analyze qBittorrent source code to extract client identification information.
Supports simple version selection (e.g., '5.0.4') or direct tarball URLs.

Options:
    -h, --help              Show this help message
    -v, --verbose           Enable verbose output
    -f, --force             Force re-download (ignore cache)
    -o, --output FORMAT     Output format: text, json, csv (default: text)
    --major-version NUM     Get latest stable release for major version (e.g., 4)
    --list-releases         List available releases and exit
    --force-latest          Use absolute latest release (including pre-releases)
    --no-cache              Disable caching
    --clear-cache           Clear download cache and exit
    --batch-update DIR      Scan directory for existing .client files and generate missing ones

Arguments:
    URL|VERSION             GitHub API tarball URL, release API endpoint, or version number
                           Examples: 5.0.4, v5.0.4, release-5.0.4
                           If not provided, uses latest stable release

Examples:
    $0                                          # Analyze latest stable release
    $0 5.0.4                                    # Analyze specific version (simple!)
    $0 v5.0.4                                   # Also works with v prefix
    $0 release-5.0.4                            # Also works with release- prefix
    $0 --major-version 4                        # Latest v4.x stable release
    $0 --list-releases                          # Show available releases
    $0 --clear-cache                            # Clear download cache
    $0 --output json 5.0.4                      # Specific version with JSON output
    $0 --batch-update resources/clients         # Add missing profiles (used by .github/workflows/update-clients.yml)
    $0 https://api.github.com/repos/qbittorrent/qBittorrent/tarball/refs/tags/release-4.6.2

EOF
}

main() {
    local url=""
    local list_releases_flag=false
    local force_latest=false
    local clear_cache_flag=false
    local batch_update_dir=""
    
    while [[ $# -gt 0 ]]; do
        case $1 in
            -h|--help)
                usage
                exit 0
                ;;
            -v|--verbose)
                VERBOSE=true
                shift
                ;;
            -f|--force)
                FORCE_DOWNLOAD=true
                shift
                ;;
            -o|--output)
                OUTPUT_FORMAT="$2"
                shift 2
                ;;
            --major-version)
                MAJOR_VERSION="$2"
                shift 2
                ;;
            --list-releases)
                list_releases_flag=true
                shift
                ;;
            --force-latest)
                force_latest=true
                shift
                ;;
            --no-cache)
                USE_CACHE=false
                shift
                ;;
            --clear-cache)
                clear_cache_flag=true
                shift
                ;;
            --batch-update)
                batch_update_dir="$2"
                shift 2
                ;;
            -*)
                error_exit "Unknown option: $1"
                ;;
            *)
                url="$1"
                shift
                ;;
        esac
    done
    
    case "$OUTPUT_FORMAT" in
        text|json|csv) ;;
        *) error_exit "Invalid output format: $OUTPUT_FORMAT" ;;
    esac
    
    check_dependencies
    
    if [[ "$USE_CACHE" == true ]]; then
        setup_cache
    fi
    
    info "Starting qBittorrent analysis..."
    
    if [[ "$list_releases_flag" == true ]]; then
        list_releases
        exit 0
    fi
    
    if [[ "$clear_cache_flag" == true ]]; then
        clear_cache
        exit 0
    fi
    
    if [[ -n "$batch_update_dir" ]]; then
        run_batch_update "$batch_update_dir"
        exit 0
    fi
    
    if [[ -n "$url" ]]; then
        if is_tarball_url "$url"; then
            info "Using provided tarball URL"
        elif is_version_number "$url"; then
            info "Looking up version: $url"
            url=$(find_release_by_version "$url")
            if [[ $? -ne 0 ]]; then
                exit 1
            fi
        else
            error_exit "Invalid input format. Expected:
  - Version number (e.g., 5.0.4, v5.0.4, release-5.0.4)
  - Tarball URL (e.g., https://api.github.com/.../tarball/refs/tags/release-X.Y.Z)
  
Use --list-releases to see available versions."
        fi
    elif [[ -n "$MAJOR_VERSION" ]]; then
        url=$(find_release_by_major_version "$MAJOR_VERSION")
    elif [[ "$force_latest" == true ]]; then
        url=$(get_latest_release_url)
    else
        url=$(get_latest_stable_release_url)
    fi
    
    local extracted_version=""
    if is_tarball_url "$url"; then
        extracted_version=$(extract_version_from_url "$url")
        if [[ -n "$extracted_version" ]]; then
            info "Detected version from URL: $extracted_version"
        fi
    fi
    
    local source_dir
    source_dir=$(download_and_extract "$url")
    
    local version
    version=$(extract_version_info "$source_dir")
    
    if [[ -n "$extracted_version" ]] && [[ "$version" != "$extracted_version" ]]; then
        warn "Version mismatch: URL suggests $extracted_version, source contains $version"
    fi
    
    local result
    result=$(extract_protocol_info "$source_dir" "$version")
    
    local peer_id_prefix
    peer_id_prefix=$(echo "$result" | jq -r '.peer_id_prefix')
    
    local client_filename="qbittorrent-${version}.client"
    info "Generating client configuration file: $client_filename"
    
    generate_client_config "$version" "$peer_id_prefix" > "$client_filename"
    
    format_output "$OUTPUT_FORMAT" "$result"
    
    info "Client configuration saved to: $client_filename"
    info "Analysis complete!"
}

main "$@"
