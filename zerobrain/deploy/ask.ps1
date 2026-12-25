# Read-Answer: asks a question and refuses an empty answer. Dot-source it: . "$PSScriptRoot\ask.ps1"
# Clears a stray Enter left in the keyboard buffer first (some terminals add one after a command, which made
# plain Read-Host return "" and empty keys get saved). Hidden answers show stars and are never printed.
function Read-Answer([string]$Prompt, [switch]$Hidden) {
  try { $Host.UI.RawUI.FlushInputBuffer() } catch {}
  while ($true) {
    if ($Hidden) {
      $s = Read-Host "$Prompt (hidden)" -AsSecureString
      $p = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($s)
      try { $v = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($p) } finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($p) }
    } else {
      $v = Read-Host $Prompt
    }
    $v = "$v".Trim()
    if ($v) { return $v }
    Write-Host "Empty. Paste it again (right-click), then press Enter." -ForegroundColor Yellow
  }
}
