#!/usr/bin/env bash
# Register App ID io.beebeeb.pass and create a macOS DEVELOPMENT provisioning profile for
# THIS Mac via the App Store Connect API. Same App Store Connect key as the release script.
#   scripts/macos/profile.sh        writes ~/Library/MobileDevice/Provisioning Profiles/<uuid>.provisionprofile
#                                   and ~/.beebeeb/pass-macos-dev.provisionprofile (what bundle-app.sh picks up)
# Env (required): BB_NOTARY_KEY_ID, BB_NOTARY_ISSUER, BB_NOTARY_KEY_PATH. No App Store/Distribution
# profiles. The key is only read to sign a short-lived JWT; nothing is printed.
set -euo pipefail
for v in BB_NOTARY_KEY_ID BB_NOTARY_ISSUER BB_NOTARY_KEY_PATH; do
  [[ -n "${!v:-}" ]] || { echo "missing environment variable $v (see the header of this script)" >&2; exit 2; }
done
export ASC_KEY_ID="$BB_NOTARY_KEY_ID"
export ASC_ISSUER="$BB_NOTARY_ISSUER"
export ASC_KEY_PATH="$BB_NOTARY_KEY_PATH"
export BUNDLE_ID="${PASS_BUNDLE_ID:-io.beebeeb.pass}"
# Apple silicon: the dev profile must list the Provisioning UDID (00006021-...), not the Hardware UUID
export HW_UUID="$(system_profiler SPHardwareDataType | awk '/Provisioning UDID/{print $3}')"
[[ -n "$HW_UUID" ]] || HW_UUID="$(system_profiler SPHardwareDataType | awk '/Hardware UUID/{print $3}')"
export OUT_DIR="${PASS_PROFILE_OUT:-$HOME/.beebeeb}"
[[ -f "$ASC_KEY_PATH" ]] || { echo "App Store Connect key not found: $ASC_KEY_PATH" >&2; exit 1; }
mkdir -p "$OUT_DIR" "$HOME/Library/MobileDevice/Provisioning Profiles"

exec /usr/bin/ruby -ropenssl -rjson -rnet/http -rbase64 -e '
def b64(s); Base64.urlsafe_encode64(s, padding: false); end
def jwt
  h = b64({alg: "ES256", kid: ENV["ASC_KEY_ID"], typ: "JWT"}.to_json)
  p = b64({iss: ENV["ASC_ISSUER"], exp: Time.now.to_i + 600, aud: "appstoreconnect-v1"}.to_json)
  key = OpenSSL::PKey::EC.new(File.read(ENV["ASC_KEY_PATH"]))
  der = key.dsa_sign_asn1(OpenSSL::Digest::SHA256.digest("#{h}.#{p}"))
  r, s = OpenSSL::ASN1.decode(der).value.map { |i| i.value.to_s(2).rjust(32, "\0") }
  "#{h}.#{p}.#{b64(r + s)}"
end
def api(method, path, body = nil)
  uri = URI("https://api.appstoreconnect.apple.com#{path}")
  req = Net::HTTP.const_get(method.capitalize).new(uri)
  req["Authorization"] = "Bearer #{jwt}"
  req["Content-Type"] = "application/json"
  req.body = body.to_json if body
  res = Net::HTTP.start(uri.host, uri.port, use_ssl: true) { |h| h.request(req) }
  j = res.body.to_s.empty? ? {} : JSON.parse(res.body)
  abort "ASC #{method} #{path.split("?")[0]} -> #{res.code}: #{(j["errors"] || []).map { |e| e["detail"] || e["title"] }.join("; ")}" unless res.code.to_i < 300
  j
end
bid = ENV["BUNDLE_ID"]
found = api("get", "/v1/bundleIds?filter%5Bidentifier%5D=#{bid}&limit=200")["data"].find { |d| d["attributes"]["identifier"] == bid }
unless found
  found = api("post", "/v1/bundleIds", data: {type: "bundleIds", attributes: {identifier: bid, name: "Beebeeb Pass", platform: "MAC_OS"}})["data"]
  warn "registered App ID #{bid}"
end
bundle_id = found["id"]
certs = api("get", "/v1/certificates?filter%5BcertificateType%5D=DEVELOPMENT,MAC_APP_DEVELOPMENT&limit=200")["data"]
# only certificates whose private key is in this keychain
local_sha = `security find-identity -v -p codesigning`.scan(/^\s*\d+\) (\h{40}) "Apple Development: /).flatten.map { |h| h.upcase }
abort "no Apple Development identity in this keychain" if local_sha.empty?
certs = certs.select { |c| local_sha.include?(OpenSSL::Digest::SHA1.hexdigest(Base64.decode64(c["attributes"]["certificateContent"])).upcase) }
abort "no ASC development certificate matches this keychain" if certs.empty?
devs = api("get", "/v1/devices?filter%5Bplatform%5D=MAC_OS&limit=200")["data"]
dev = devs.find { |d| d["attributes"]["udid"].to_s.casecmp?(ENV["HW_UUID"]) }
abort "this Mac (#{ENV["HW_UUID"]}) is not a registered device" unless dev
prof = api("post", "/v1/profiles", data: {type: "profiles",
  attributes: {name: "Beebeeb Pass macOS Dev #{Time.now.strftime("%Y%m%d%H%M%S")}", profileType: "MAC_APP_DEVELOPMENT"},
  relationships: {bundleId: {data: {type: "bundleIds", id: bundle_id}},
                  certificates: {data: certs.map { |c| {type: "certificates", id: c["id"]} }},
                  devices: {data: [{type: "devices", id: dev["id"]}]}}})["data"]
raw = Base64.decode64(prof["attributes"]["profileContent"])
uuid = prof["attributes"]["uuid"]
File.binwrite(File.join(ENV["OUT_DIR"], "pass-macos-dev.provisionprofile"), raw)
File.binwrite(File.join(Dir.home, "Library/MobileDevice/Provisioning Profiles", "#{uuid}.provisionprofile"), raw)
puts "profile #{uuid} written to #{ENV["OUT_DIR"]}/pass-macos-dev.provisionprofile"
'
