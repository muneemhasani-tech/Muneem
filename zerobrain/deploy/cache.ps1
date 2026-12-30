# Windows side of deploy/cache.sh: copies the compressed build cache between Ubuntu and D:\zb-backup\build-cache.
#   powershell -File zerobrain\deploy\cache.ps1 save      newest Ubuntu copy -> D: (nothing is deleted)
#   powershell -File zerobrain\deploy\cache.ps1 restore   newest D: copy -> Ubuntu ~/zb-cache-backup (then cache.sh restore)
# Ubuntu often cannot read D: directly, so the copy goes through \\wsl.localhost. Upload the D: file to the Drive folder
# "ZeroBrain build cache" as the spare copy.
param([ValidateSet("save", "restore")][string]$Do = "save")
$wsl = "\\wsl.localhost\Ubuntu\home\muneem\zb-cache-backup"
$d = "D:\zb-backup\build-cache"
New-Item -ItemType Directory -Force $d | Out-Null
if ($Do -eq "save") {
  $f = Get-ChildItem $wsl -Filter "zb-build-cache-*.tar.xz" | Sort-Object LastWriteTime -Descending | Select-Object -First 1
  if (-not $f) { Write-Output "no saved copy in Ubuntu; run cache.sh save first"; exit 1 }
  Copy-Item $f.FullName $d -Force
  Write-Output ("copied {0} ({1:N0} MB) to {2}" -f $f.Name, ($f.Length / 1MB), $d)
} else {
  $f = Get-ChildItem $d -Filter "zb-build-cache-*.tar.xz" | Sort-Object LastWriteTime -Descending | Select-Object -First 1
  if (-not $f) { Write-Output "no copy on D:"; exit 1 }
  Copy-Item $f.FullName $wsl -Force
  Write-Output ("copied {0} back to Ubuntu; now run: wsl bash ~/Muneem/zerobrain/deploy/cache.sh restore" -f $f.Name)
}
