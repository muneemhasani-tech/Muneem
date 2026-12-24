# Run this yourself: it stores secrets on Cloudflare and points the TEST bot at the cloud.
# It never prints a key. The live bot is not touched.
# -FromClipboard: take the token from the clipboard (copied in BotFather) and clear the clipboard afterwards.
param([switch]$FromClipboard)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$envFile = Join-Path $PSScriptRoot '..\.env'  # zerobrain's .env (this folder is zerobrain/edge)
$vals = @{}
Get-Content $envFile | ForEach-Object { if ($_ -match '^\s*([A-Z_]+)\s*=\s*(.*)$') { $vals[$Matches[1]] = $Matches[2].Trim().Trim('"') } }
if (-not $vals['LLM_API_KEY'] -or -not $vals['TELEGRAM_USER_ID']) { throw "LLM_API_KEY or TELEGRAM_USER_ID missing in $envFile" }

if ($FromClipboard) {
    $testToken = ((Get-Clipboard -Raw) -replace '\s', '')
    Set-Clipboard -Value ' '
} else {
    $sec = Read-Host -AsSecureString 'Paste the TEST bot token from BotFather (input hidden)'
    $testToken = [Runtime.InteropServices.Marshal]::PtrToStringAuto([Runtime.InteropServices.Marshal]::SecureStringToBSTR($sec))
}
$testToken = $testToken.Trim()
if ($testToken -notmatch '^\d+:[\w-]{30,}$') { throw 'That does not look like a bot token.' }
if ($vals['TELEGRAM_BOT_TOKEN'] -eq $testToken) { throw 'That is the LIVE bot token. Create a separate test bot first.' }

function New-Secret { -join ((1..40) | ForEach-Object { '{0:x}' -f (Get-Random -Maximum 16) }) }
$webhookSecret = New-Secret
$edgeKey = New-Secret

# Windows PowerShell's pipe into a native program alters the bytes, so the value goes through a
# temp file (exact bytes, no newline) that is deleted right after.
function Put-Secret($name, $value) {
    $tmp = [IO.Path]::GetTempFileName()
    try {
        [IO.File]::WriteAllText($tmp, $value, (New-Object Text.ASCIIEncoding))
        $out = (cmd /c "npx wrangler secret put $name < `"$tmp`"" 2>&1 | Out-String)
    } finally { Remove-Item $tmp -Force -ErrorAction SilentlyContinue }
    if ($out -notmatch 'Success') { throw "wrangler could not store $name (run 'npx wrangler login' and retry)" }
    "stored $name"
}
$ErrorActionPreference = 'Continue'  # wrangler writes progress to stderr
Put-Secret 'TELEGRAM_BOT_TOKEN' $testToken
Put-Secret 'TELEGRAM_USER_ID' $vals['TELEGRAM_USER_ID']
Put-Secret 'WEBHOOK_SECRET' $webhookSecret
Put-Secret 'EDGE_KEY' $edgeKey
Put-Secret 'LLM_API_KEY' $vals['LLM_API_KEY']

$ErrorActionPreference = 'Stop'
$url = 'https://zerobrain-edge.zerobrain-edge.workers.dev/tg/webhook'
$body = @{ url = $url; secret_token = $webhookSecret; allowed_updates = @('message'); drop_pending_updates = $true } | ConvertTo-Json
$r = Invoke-RestMethod -Method Post -Uri "https://api.telegram.org/bot$testToken/setWebhook" -ContentType 'application/json' -Body $body
"Telegram setWebhook (test bot): ok=$($r.ok) $($r.description)"

# For the laptop side later (kept outside any repo, readable only by you)
$local = "$env:USERPROFILE\.zerobrain-edge.env"
@("EDGE_URL=https://zerobrain-edge.zerobrain-edge.workers.dev", "EDGE_KEY=$edgeKey", "TEST_BOT_TOKEN=$testToken") | Set-Content -Encoding ascii $local
icacls $local /inheritance:r /grant:r "$($env:USERNAME):(R,W)" | Out-Null
"Saved laptop settings to $local (only your account can read it)."
"Done. Now send 'hello' and '/status' to your TEST bot in Telegram."
