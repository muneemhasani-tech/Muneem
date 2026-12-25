# Gets your TikTok refresh token and saves it as the live Worker's secret TIKTOK_REFRESH_TOKEN.
# You sign in and tap Authorize yourself. The client secret and the token are typed or passed hidden: nothing is
# printed, nothing goes into a chat. Run it from PowerShell in the zerobrain folder:
#   .\deploy\tiktok-token.ps1 -RedirectUri "https://<your worker address>/tiktok-callback"
# Add -Direct only after you added Direct Post (the video.publish scope) to your TikTok app.
param(
  [Parameter(Mandatory = $true)][string]$RedirectUri,
  [switch]$Direct
)
$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "ask.ps1")
Set-Location (Join-Path $PSScriptRoot "..\edge")

function Get-Plain([Security.SecureString]$s) {
  $p = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($s)
  try { [Runtime.InteropServices.Marshal]::PtrToStringBSTR($p) } finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($p) }
}

# Read-Answer refuses empty answers: a stray Enter in some terminals once sent an empty key and secret to TikTok
$clientKey = Read-Answer "TikTok Client key"
$clientSecret = Read-Answer "TikTok Client secret" -Hidden
$scope = "user.info.basic,video.upload"
if ($Direct) { $scope = "$scope,video.publish" }
$state = [guid]::NewGuid().ToString("N")
$q = "client_key=$([uri]::EscapeDataString($clientKey))&scope=$([uri]::EscapeDataString($scope))&response_type=code" +
     "&redirect_uri=$([uri]::EscapeDataString($RedirectUri))&state=$state"
Write-Host "A TikTok page opens in your browser. Sign in, check the account, and tap Authorize."
Start-Process "https://www.tiktok.com/v2/auth/authorize/?$q"

Write-Host "Then you land on a page that says 'not found'. That is fine."
$back = Read-Answer "Copy the whole address from the address bar and paste it here" -Hidden
$params = @{}
foreach ($pair in ([uri]$back).Query.TrimStart("?").Split("&")) {
  $kv = $pair.Split("=", 2)
  if ($kv.Count -eq 2) { $params[$kv[0]] = [uri]::UnescapeDataString($kv[1].Replace("+", " ")) }
}
if ($params["error"]) { Write-Host "TikTok said: $($params['error']) $($params['error_description'])"; exit 1 }
if ($params["state"] -ne $state) { Write-Host "That address is not from this sign-in (the check value differs). Run the script again."; exit 1 }
if (-not $params["code"]) { Write-Host "The address has no code in it. Run the script again and copy the full address."; exit 1 }

$body = @{ client_key = $clientKey; client_secret = $clientSecret; code = $params["code"]; grant_type = "authorization_code"; redirect_uri = $RedirectUri }
try {
  $r = Invoke-RestMethod -Method Post -Uri "https://open.tiktokapis.com/v2/oauth/token/" -ContentType "application/x-www-form-urlencoded" -Body $body
} catch {
  $msg = $_.ErrorDetails.Message
  if (-not $msg) { $msg = $_.Exception.Message }
  Write-Host "TikTok refused the exchange: $msg"; exit 1
}
if (-not $r.refresh_token) { Write-Host "TikTok said: $($r.error) $($r.error_description)"; exit 1 }

# straight into wrangler's input: the token is never shown
$r.refresh_token | npx wrangler secret put TIKTOK_REFRESH_TOKEN -c wrangler.live.toml
if ($LASTEXITCODE -ne 0) { Write-Host "wrangler could not save it. Run 'npx wrangler login' and try again."; exit 1 }
$days = [int]([double]$r.refresh_expires_in / 86400)
Write-Host "Saved TIKTOK_REFRESH_TOKEN. Permissions: $($r.scope). TikTok says it lasts about $days days; ZeroBrain renews it by itself."
