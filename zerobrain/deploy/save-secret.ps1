# Saves one secret on the live Worker without ever showing it, from any folder.
#   .\deploy\save-secret.ps1 YT_CLIENT_SECRET
#   .\deploy\save-secret.ps1 WA_PHONE_NUMBER_ID -Visible      (for ids that are not secret: shows what you paste)
# Why this exists (25 Dec 2026): in some terminals (the Claude app's Terminal panel) a stray Enter answers the first
# question after a command, so plain `Read-Host` or `npx wrangler secret put` saved EMPTY keys. This script clears
# that Enter first and keeps asking until it gets a real answer.
param(
  [Parameter(Mandatory = $true)][ValidatePattern('^[A-Z][A-Z0-9_]*$')][string]$Name,
  [switch]$Visible
)
$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "ask.ps1")
Set-Location (Join-Path $PSScriptRoot "..\edge")
$v = Read-Answer $Name -Hidden:(-not $Visible)
$v | npx wrangler secret put $Name -c wrangler.live.toml
if ($LASTEXITCODE -ne 0) { Remove-Variable v; Write-Host "Not saved: wrangler reported an error above." -ForegroundColor Red; exit 1 }
Remove-Variable v
Write-Host "$Name saved. Wait one minute before testing it." -ForegroundColor Green
