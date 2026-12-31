#!/usr/bin/env bash
# Sends the browser extension to its stores: run by release.yml (extension-stores) for a version tag.
#   scripts/extension-stores.sh chrome <zip>    upload to the Chrome Web Store and submit it for review
#   scripts/extension-stores.sh firefox         upload extension/ to Firefox Add-ons as a new listed version
# Setup and the secrets: docs/chrome-web-store.md › Automatic uploads.
#
# Chrome: Chrome Web Store API v2 with a service account. CWS_SERVICE_ACCOUNT_JSON is the account's
# JSON key; the access token is made from it here (a JWT signed with openssl, exchanged at Google's
# token endpoint), so nothing beyond curl, jq and openssl is needed. CWS_PUBLISHER_ID is the
# publisher (Developer Dashboard › Publisher › Settings), CWS_ITEM_ID the extension's id.
# Firefox: web-ext sign with the AMO API key (WEB_EXT_API_KEY, the JWT issuer) and its secret
# (WEB_EXT_API_SECRET). Neither waits for the review.
set -euo pipefail
store=${1:?usage: scripts/extension-stores.sh chrome <zip> | firefox}
root=$(cd "$(dirname "$0")/.." && pwd)

b64url() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }

chrome_token() {
  local key now header claims unsigned sig
  key=$(mktemp); trap 'rm -f "$key"' RETURN
  jq -r .private_key <<<"$CWS_SERVICE_ACCOUNT_JSON" >"$key"
  now=$(date +%s)
  header=$(printf '{"alg":"RS256","typ":"JWT"}' | b64url)
  claims=$(jq -cn --arg iss "$(jq -r .client_email <<<"$CWS_SERVICE_ACCOUNT_JSON")" --argjson now "$now" \
    '{iss:$iss, scope:"https://www.googleapis.com/auth/chromewebstore",
      aud:"https://oauth2.googleapis.com/token", iat:$now, exp:($now+3600)}' | b64url)
  unsigned="$header.$claims"
  sig=$(printf '%s' "$unsigned" | openssl dgst -sha256 -sign "$key" | b64url)
  curl -sS --fail-with-body https://oauth2.googleapis.com/token \
    --data-urlencode grant_type=urn:ietf:params:oauth:grant-type:jwt-bearer \
    --data-urlencode "assertion=$unsigned.$sig" | jq -er .access_token
}

case $store in
chrome)
  zip=${2:?the extension zip}
  : "${CWS_SERVICE_ACCOUNT_JSON:?}" "${CWS_PUBLISHER_ID:?}" "${CWS_ITEM_ID:?}"
  token=$(chrome_token)
  item="publishers/$CWS_PUBLISHER_ID/items/$CWS_ITEM_ID"
  auth=(-H "Authorization: Bearer $token")
  echo "› upload $(basename "$zip") to the Chrome Web Store"
  up=$(curl -sS --fail-with-body "${auth[@]}" -X POST -T "$zip" \
    "https://chromewebstore.googleapis.com/upload/v2/$item:upload")
  echo "$up"
  state=$(jq -r .uploadState <<<"$up")
  for _ in $(seq 30); do
    [[ $state == IN_PROGRESS ]] || break
    sleep 10
    state=$(curl -sS --fail-with-body "${auth[@]}" \
      "https://chromewebstore.googleapis.com/v2/$item:fetchStatus" | jq -r .lastAsyncUploadState)
    echo "  upload: $state"
  done
  [[ $state == SUCCEEDED ]] || { echo "::error::Chrome Web Store upload: $state"; exit 1; }
  echo "› submit for review (published when approved)"
  pub=$(curl -sS --fail-with-body "${auth[@]}" -H "Content-Type: application/json" -X POST \
    -d '{"publishType":"DEFAULT_PUBLISH"}' "https://chromewebstore.googleapis.com/v2/$item:publish")
  echo "$pub"
  echo "Chrome Web Store: $(jq -r .state <<<"$pub")" >>"${GITHUB_STEP_SUMMARY:-/dev/null}"
  ;;
firefox)
  : "${WEB_EXT_API_KEY:?}" "${WEB_EXT_API_SECRET:?}"
  echo "› upload extension/ to Firefox Add-ons as a new listed version"
  # --approval-timeout 0: don't wait for Mozilla's signing; the version shows in the Developer Hub
  npx --yes web-ext@8 sign --channel listed --source-dir "$root/extension" \
    --artifacts-dir "$(mktemp -d)" --approval-timeout 0
  echo "Firefox Add-ons: new version uploaded" >>"${GITHUB_STEP_SUMMARY:-/dev/null}"
  ;;
*) echo "unknown store: $store" >&2; exit 2 ;;
esac
