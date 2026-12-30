# L'installateur sur un PC sans Windows App Runtime : l'application s'installe, s'ouvre et prend
# WinUI dans son propre dossier. Utilisé par desktop.yml.
param([Parameter(Mandatory)][string]$Setup)
$ErrorActionPreference = 'Stop'

Get-AppxPackage *WindowsAppRuntime* | ForEach-Object { Write-Host "Retiré : $($_.Name)"; Remove-AppxPackage $_ -ErrorAction SilentlyContinue }

"Installateur : {0:N1} Mo" -f ((Get-Item $Setup).Length / 1MB)
# Sans -Wait, qui attendrait aussi l'application que l'installateur lance
$i = Start-Process $Setup -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -PassThru
if (-not $i.WaitForExit(180000)) { throw 'L''installateur ne finit pas' }
Get-Process thermobox -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep 2
$dir = "$env:LOCALAPPDATA\Programs\ThermoBox"
"Installée : {0:N1} Mo" -f ((Get-ChildItem $dir -Recurse -File | Measure-Object Length -Sum).Sum / 1MB)
Get-ChildItem $dir -Recurse -File | Sort-Object Length -Descending | Select-Object -First 12 | ForEach-Object { "  {0,7:N2} Mo  {1}" -f ($_.Length / 1MB), $_.Name }

$log = "$env:TEMP\thermobox.log"
$p = Start-Process "$dir\thermobox.exe" -PassThru -RedirectStandardError $log
Start-Sleep 15
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
[System.Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
$jpg = "$env:TEMP\essai.jpg"
$i.Save($jpg, [System.Drawing.Imaging.ImageFormat]::Jpeg)
$t = [Convert]::ToBase64String([IO.File]::ReadAllBytes($jpg))
for ($n = 0; $n -lt $t.Length; $n += 4000) { "IMAGE windows " + $t.Substring($n, [Math]::Min(4000, $t.Length - $n)) }

$p.Refresh()
if ($p.HasExited) { Get-Content $log; throw "L'application s'est fermée (code $($p.ExitCode))" }
$xaml = $p.Modules | Where-Object ModuleName -ieq 'Microsoft.ui.xaml.dll'
"Fenêtre : « $($p.MainWindowTitle) », WinUI : $($xaml.FileName)"
"Mémoire : {0:N0} Mo" -f ($p.WorkingSet64 / 1MB)
Get-Content $log
if (-not $xaml -or -not $xaml.FileName.StartsWith($dir, 'OrdinalIgnoreCase')) { throw 'WinUI ne vient pas du dossier de l''application' }
if ($p.MainWindowHandle -eq 0) { throw 'Aucune fenêtre' }
Stop-Process $p -Force
