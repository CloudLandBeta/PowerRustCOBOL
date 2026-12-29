//! The install script for Windows (PowerShell 5.1 and 7): checks before it changes anything, undoes
//! what it did when a step fails, and can be run again to update. The Backend becomes a Windows
//! service that runs as its own virtual account (`NT SERVICE\<name>`), with no password to keep.

use super::{msg, msg_for, ps_quote, usage_lines, with_slots, Install, KEYS};

pub(super) fn script(i: &Install) -> String {
    let b = i.backend.as_ref();
    let mut s = String::from('\u{feff}');
    s.push_str(&format!(
        "# {project}: installs the application on this computer (PowerRustCOBOL AI, Package).\n# It writes the web files, the Backend as a Windows service, and an nginx site; it needs this file's package ({zip}) beside it.\n#   powershell -ExecutionPolicy Bypass -File .\\{script} -NginxDir <nginx-folder>      (as Administrator)\n# Run it again to update: the records in data\\, the environment file and the logs are kept.\n#Requires -Version 5.1\n",
        project = i.project.replace(['\n', '\r'], " "),
        zip = i.zip_name(),
        script = i.script_name(),
    ));
    s.push_str("[CmdletBinding()]\nparam(\n    [Parameter(Position = 0)][string]$NginxDir = '',\n    [string]$InstallDir = '',\n    [string]$ServerName = '',\n    [string]$Cert = '',\n    [string]$Key = '',\n    [string]$EnvFile = '',\n    [switch]$OtherServer,\n    [switch]$Help,\n    [Parameter(ValueFromRemainingArguments = $true)][string[]]$Rest\n)\n\n");
    s.push_str("$ErrorActionPreference = 'Stop'\ntry { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch { }\n\n");

    let var = |name: &str, value: &str| format!("${name} = {}\n", ps_quote(value));
    let flag = |name: &str, on: bool| format!("${name} = ${}\n", if on { "true" } else { "false" });
    s.push_str(&var("Project", &i.project.replace(['\n', '\r'], " ")));
    s.push_str(&var("Slug", &i.slug));
    s.push_str(&var("Service", &i.service()));
    s.push_str(&var("Zip", &i.zip_name()));
    s.push_str(&var("ZipSha256", &i.zip_sha256));
    s.push_str(&var("Exe", b.map(|b| b.exe.as_str()).unwrap_or("")));
    s.push_str(&var("ListenHost", &b.map(|b| b.addr.rsplit_once(':').map(|(h, _)| h.trim_matches(|c| c == '[' || c == ']').to_owned()).unwrap_or_else(|| "127.0.0.1".into())).unwrap_or_else(|| "127.0.0.1".into())));
    s.push_str(&format!("$Port = {}\n", b.map(|b| b.port).unwrap_or(0)));
    s.push_str(&flag("Wss", i.wss));
    s.push_str(&flag("HasBackend", b.is_some()));
    s.push_str(&var("Serves", i.serves.word()));
    s.push_str(&flag("HasKb", b.is_some_and(|b| b.has_kb)));
    s.push_str(&var("ServerNameDefault", &i.server_name));
    s.push_str(&var("Placeholder", super::SERVER_PLACEHOLDER));
    s.push_str(&var("FolderName", &i.folder_name()));
    s.push_str(&format!("$Required = @({})\n", b.map(|b| b.required_secrets.iter().map(|n| ps_quote(n)).collect::<Vec<_>>().join(", ")).unwrap_or_default()));
    s.push_str("$InstallDefault = Join-Path $env:ProgramFiles $FolderName\n$StateDir = Join-Path $env:ProgramData $Slug\n$LogDir = Join-Path $StateDir 'logs'\n\n");

    s.push_str("$M = @{\n");
    for key in KEYS {
        s.push_str(&format!("    {} = {}\n", ps_quote(key), ps_quote(&with_slots(msg_for(key, i.serves, i.lang), |n| format!("{{{n}}}")))));
    }
    s.push_str("}\n\n");

    let lines = usage_lines(
        i,
        |name| {
            let (flag, value) = match name {
                "install-dir" => ("-InstallDir", "DIR"),
                "server-name" => ("-ServerName", "NAME"),
                "other-server" => ("-OtherServer", ""),
                "cert" => ("-Cert", "FILE"),
                "key" => ("-Key", "FILE"),
                _ => ("-EnvFile", "FILE"),
            };
            format!("{flag} {value}")
        },
        "-NginxDir FOLDER",
    );
    s.push_str("$Usage = @'\n");
    s.push_str(&format!("{}: powershell -ExecutionPolicy Bypass -File .\\{} -NginxDir <nginx-folder> [options]\n\n", msg("usage", i.lang), i.script_name()));
    for (flag, text) in lines {
        s.push_str(&format!("  {flag:<26} {text}\n"));
    }
    s.push_str("'@\n\n");

    s.push_str(COMMON);
    s.push_str("$SiteTemplate = @'\n");
    s.push_str(&i.site_template());
    s.push_str("'@\n\n");
    s.push_str(ASK);
    s.push_str(MAIN);
    s
}

/// The file a person double-clicks on Windows (spec 118 R5, R9): it starts the script beside it, which asks and then
/// asks Windows for administrator rights itself. ASCII and CRLF, as `cmd.exe` reads it; the script's name is the package's
/// file stem, letters, digits, `.`, `_` and `-` only, so nothing in it is a `cmd` metacharacter.
pub(super) fn launcher(i: &super::Install) -> String {
    [
        "@echo off".to_owned(),
        "rem Double-click this file to install the application. It runs the PowerShell script beside it, which asks a few questions.".to_owned(),
        "cd /d \"%~dp0\"".to_owned(),
        format!("powershell.exe -NoProfile -ExecutionPolicy Bypass -File \"%~dp0{}\"", i.script_name()),
        String::new(),
    ]
    .join("\r\n")
}

const COMMON: &str = r##"function Msg([string]$key, [object[]]$a) { if ($a) { return ($M[$key] -f $a) } else { return $M[$key] } }
function Say([string]$t) { Write-Host "==> $t" }
function Warn([string]$t) { Write-Host "!   $t" -ForegroundColor Yellow }
function Err([string]$t) { [Console]::Error.WriteLine("!! $t") }
function Die-Usage([string]$t) { Err $t; [Console]::Error.WriteLine($Usage); exit 2 }
function Abs-Path([string]$p) { return [System.IO.Path]::GetFullPath($p) }
function Fwd([string]$p) { return $p.Replace('\', '/') }
function Test-Port([string]$h, [int]$p) {
    $c = New-Object System.Net.Sockets.TcpClient
    try { $r = $c.BeginConnect($h, $p, $null, $null); return ($r.AsyncWaitHandle.WaitOne(500) -and $c.Connected) } catch { return $false } finally { $c.Close() }
}
# A program of the system run to the end, its two output streams read, its exit code returned: PowerShell 5.1
# turns a native program's standard error into errors unless this is how it is called.
function Run-Native([string]$exe, [string[]]$argv) {
    $old = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try { $out = & $exe @argv 2>&1 | ForEach-Object { "$_" }; $code = $LASTEXITCODE } finally { $ErrorActionPreference = $old }
    return [pscustomobject]@{ Code = $code; Output = ($out -join "`n") }
}
function Must-Native([string]$exe, [string[]]$argv) {
    $r = Run-Native $exe $argv
    if ($r.Code -ne 0) { throw ("{0} {1}: {2}" -f $exe, ($argv -join ' '), $r.Output) }
}

# What this run changed, undone in reverse order when a step fails.
$Undo = New-Object System.Collections.Generic.List[scriptblock]
function Add-Undo([scriptblock]$s) { $script:Undo.Add($s) }
function Invoke-Rollback {
    if ($script:Undo.Count -eq 0) { return }
    for ($n = $script:Undo.Count - 1; $n -ge 0; $n--) { $undo = $script:Undo[$n]; try { & $undo } catch { } }
    Say (Msg 's_restored')
}
$Step = ''
function Step([string]$t) { $script:Step = $t; Say $t }
"##;

/// The questions, asked when the script starts with no parameter in a window a person sees (spec 118 R6, R7, R9): in that
/// window, each with its default; then the script starts itself again **elevated**, with the answers as its parameters, in
/// a new window that stays open at its end. The command of that window is quoted once and handed over encoded
/// (`-EncodedCommand`), so no path with a space or a quote can break it.
const ASK: &str = r##"# ---- the questions (no parameter, and a person at the window) ----
function Q([string]$s) { return "'" + $s.Replace("'", "''") + "'" }
function Pause-Close { Write-Host ''; [void](Read-Host -Prompt (Msg 'q_close')) }
function Clean-Path([string]$p) {
    $p = $p.Trim().Trim('"').Trim("'")
    if ($p -eq '~' -or $p.StartsWith('~\') -or $p.StartsWith('~/')) { $p = $HOME + $p.Substring(1) }
    return $p
}
function Has-NginxConf([string]$p) { return ($p -and ((Test-Path -LiteralPath (Join-Path $p 'conf\nginx.conf')) -or (Test-Path -LiteralPath (Join-Path $p 'nginx.conf')))) }
$CheckNginx = { param($v) $p = Clean-Path $v; if (Has-NginxConf $p) { return (Resolve-Path -LiteralPath $p).Path.TrimEnd('\') }; Err (Msg 'e_bad_nginx' @($p)); return $null }
$CheckInstall = { param($v) $p = Clean-Path $v; if ($p -and [System.IO.Path]::IsPathRooted($p) -and $p -notmatch '[\x00-\x1f"*?<>|]') { return (Abs-Path $p).TrimEnd('\') }; Err (Msg 'e_path' @($p)); return $null }
$CheckServer = {
    param($v)
    if ($v -notmatch '^[A-Za-z0-9._* -]+$') { Err (Msg 'e_name' @($v)); return $null }
    $first = ($v.Trim() -split ' ')[0]
    if ($HasBackend -and ($first -eq '_' -or $first.Contains('*'))) { Err (Msg 'e_host' @($first)); return $null }
    return $v
}
# A phone's application carries the server it was built to call (spec 127): is it one of these names?
function Calls-This([string]$names) {
    if ($Serves -ne 'mobile' -or -not $ServerNameDefault) { return $true }
    foreach ($n in ($names.Trim() -split '\s+')) { if ($ServerNameDefault -like $n) { return $true } }
    return $false
}
$CheckFile = { param($v) $p = Clean-Path $v; if ($p -and (Test-Path -LiteralPath $p -PathType Leaf) -and $p -notmatch '"') { return (Abs-Path $p) }; Err (Msg 'e_file' @($p)); return $null }
$CheckSecret = { param($v) if ($v) { return $v }; Err (Msg 'q_empty'); return $null }
# Asks until the check takes the answer; Enter takes the default.
function Ask([string]$label, [string]$default, [scriptblock]$check, [switch]$Hidden) {
    while ($true) {
        $prompt = if ($default) { "$label [$default]" } else { $label }
        if ($Hidden) {
            $secure = Read-Host -Prompt $prompt -AsSecureString
            $v = [Runtime.InteropServices.Marshal]::PtrToStringBSTR([Runtime.InteropServices.Marshal]::SecureStringToBSTR($secure))
        } else {
            $v = Read-Host -Prompt $prompt
        }
        if (-not $v) { $v = $default }
        $r = & $check $v
        if ($null -ne $r) { return $r }
    }
}
function Ask-All {
    Write-Host ''
    Say (Msg 'q_intro' @($Project))
    Write-Host ''
    $cands = @('C:\nginx', 'C:\tools\nginx', (Join-Path $env:ProgramFiles 'nginx'))
    $cands += @(Get-ChildItem -LiteralPath 'C:\' -Directory -Filter 'nginx*' -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName })
    $g = Get-Command nginx.exe -ErrorAction SilentlyContinue
    if ($g) { $cands += (Split-Path $g.Source -Parent) }
    $found = ''
    foreach ($c in $cands) { if (Has-NginxConf $c) { $found = $c; break } }
    $d = if ($script:NginxDir) { $script:NginxDir } else { $found }
    $script:NginxDir = Ask (Msg 'q_nginx') $d $CheckNginx
    $script:InstallDir = Ask (Msg 'q_install') $script:InstallDir $CheckInstall
    if (-not $script:ServerName) { $script:ServerName = [System.Net.Dns]::GetHostName() }
    while ($true) {
        $script:ServerName = Ask (Msg 'q_server') $script:ServerName $CheckServer
        if (Calls-This $script:ServerName) { break }
        Warn (Msg 'w_other' @($script:ServerName, $ServerNameDefault))
        $a = Read-Host -Prompt (Msg 'q_other')
        if ($a -match '^[yYsSoO]') { $script:OtherServer = $true; break }
        $script:ServerName = $ServerNameDefault
    }
    if ($Wss) {
        $script:Cert = Ask (Msg 'q_cert') $script:Cert $CheckFile
        $script:Key = Ask (Msg 'q_key') $script:Key $CheckFile
    }
    $envTmp = ''
    if ($HasBackend -and $Required.Count -gt 0) {
        if (Test-Path -LiteralPath (Join-Path $StateDir 'backend.env')) {
            Say (Msg 'q_kept')
        } else {
            $lines = foreach ($n in $Required) { $v = Ask (Msg 'q_secret' @($n)) '' $CheckSecret -Hidden; "$n=$v" }
            $envTmp = Join-Path ([System.IO.Path]::GetTempPath()) ("$Slug-env-" + [guid]::NewGuid().ToString('N') + '.txt')
            [System.IO.File]::WriteAllText($envTmp, (($lines -join "`r`n") + "`r`n"), (New-Object System.Text.UTF8Encoding($false)))
        }
    }
    Write-Host ''
    Write-Host (Msg 'q_summary')
    Write-Host ('  ' + (Msg 'q_nginx') + ': ' + $script:NginxDir)
    Write-Host ('  ' + (Msg 'q_install') + ': ' + $script:InstallDir)
    Write-Host ('  ' + (Msg 'q_server') + ': ' + $script:ServerName)
    if ($Wss) { Write-Host ('  ' + (Msg 'q_cert') + ': ' + $script:Cert); Write-Host ('  ' + (Msg 'q_key') + ': ' + $script:Key) }
    Write-Host ''
    $a = Read-Host -Prompt (Msg 'q_confirm')
    if ($a -match '^[nN]') {
        if ($envTmp) { Remove-Item -LiteralPath $envTmp -Force -ErrorAction SilentlyContinue }
        Say (Msg 'q_cancel'); Pause-Close; exit 1
    }
    # The same script again, elevated, with the answers as its parameters; its window stays open at its end.
    $cmd = '& ' + (Q $PSCommandPath) + ' -NginxDir ' + (Q $script:NginxDir) + ' -InstallDir ' + (Q $script:InstallDir) + ' -ServerName ' + (Q $script:ServerName)
    if (-not (Calls-This $script:ServerName)) { $cmd += ' -OtherServer' }
    if ($Wss) { $cmd += ' -Cert ' + (Q $script:Cert) + ' -Key ' + (Q $script:Key) }
    if ($envTmp) { $cmd += ' -EnvFile ' + (Q $envTmp) }
    $cmd += '; $code = $LASTEXITCODE; Write-Host ''''; [void](Read-Host -Prompt ' + (Q (Msg 'q_close')) + '); exit $code'
    $enc = [Convert]::ToBase64String([System.Text.Encoding]::Unicode.GetBytes($cmd))
    Say (Msg 'q_admin_win')
    $code = 1
    try {
        $p = Start-Process -FilePath (Get-Process -Id $PID).Path -Verb RunAs -ArgumentList @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-EncodedCommand', $enc) -Wait -PassThru
        $code = $p.ExitCode
    } catch {
        Err (Msg 'q_no_admin'); Pause-Close
    } finally {
        if ($envTmp) { Remove-Item -LiteralPath $envTmp -Force -ErrorAction SilentlyContinue }
    }
    exit $code
}

"##;

const MAIN: &str = r##"# ---- the parameters (before anything is touched) ----
if ($Help) { [Console]::Out.WriteLine($Usage); exit 0 }
if ($Rest -and $Rest.Count -gt 0) { Die-Usage (Msg 'e_unknown' @($Rest[0])) }
# No parameter and a person at the window (a double-click, or the command typed bare): the script asks.
$Questions = ($PSBoundParameters.Count -eq 0) -and [Environment]::UserInteractive -and -not [Console]::IsInputRedirected
if (-not $NginxDir -and -not $Questions) { Die-Usage (Msg 'e_no_nginx') }

# What the last run chose is the default of this one; a parameter wins.
$StateFile = Join-Path $StateDir 'install.conf'
$LastName = ''
$LastCalled = ''
if (Test-Path -LiteralPath $StateFile) {
    foreach ($l in (Get-Content -LiteralPath $StateFile)) {
        $k, $v = $l -split '=', 2
        switch ($k) {
            'NGINX' { if (-not $NginxDir) { $NginxDir = $v } }
            'INSTALL_DIR' { if (-not $InstallDir) { $InstallDir = $v } }
            'SERVER_NAME' { $LastName = $v; if (-not $ServerName) { $ServerName = $v } }
            'APPLICATION_CALLS' { $LastCalled = $v }
            'CERT' { if (-not $Cert) { $Cert = $v } }
            'KEY' { if (-not $Key) { $Key = $v } }
        }
    }
}
if (-not $InstallDir) { $InstallDir = $InstallDefault }
if (-not $ServerName) { $ServerName = $ServerNameDefault }
if ($Questions) { Ask-All }

if (-not (Test-Path -LiteralPath $NginxDir -PathType Container)) { Die-Usage (Msg 'e_bad_nginx' @($NginxDir)) }
$NginxDir = (Resolve-Path -LiteralPath $NginxDir).Path.TrimEnd('\')
if (Test-Path -LiteralPath (Join-Path $NginxDir 'conf\nginx.conf')) {
    $Conf = Join-Path $NginxDir 'conf\nginx.conf'
    $Prefix = $NginxDir
} elseif (Test-Path -LiteralPath (Join-Path $NginxDir 'nginx.conf')) {
    $Conf = Join-Path $NginxDir 'nginx.conf'
    $Prefix = if ((Split-Path $NginxDir -Leaf) -eq 'conf') { Split-Path $NginxDir -Parent } else { $NginxDir }
} else {
    Die-Usage (Msg 'e_bad_nginx' @($NginxDir))
}
$ConfDir = Split-Path $Conf -Parent

if (-not [System.IO.Path]::IsPathRooted($InstallDir) -or $InstallDir -match '[\x00-\x1f"*?<>|]') { Die-Usage (Msg 'e_path' @($InstallDir)) }
$InstallDir = (Abs-Path $InstallDir).TrimEnd('\')
if (-not $ServerName) { Die-Usage (Msg 'e_server' @('-ServerName')) }
if ($ServerName -notmatch '^[A-Za-z0-9._* -]+$') { Die-Usage (Msg 'e_name' @($ServerName)) }
# A browser names the site in lowercase, whatever was typed: the page, backend.toml and nginx say it the same way.
$ServerName = $ServerName.ToLowerInvariant()
# The page reaches the server by the first name (spec 119): a real name or address, never a wildcard.
$PageHost = ($ServerName.Trim() -split ' ')[0]
if ($HasBackend -and ($PageHost -eq '_' -or $PageHost.Contains('*'))) { Die-Usage (Msg 'e_host' @($PageHost)) }
# A name the application does not call needs a yes, which the last run may have had for this same pair.
$Other = -not (Calls-This $ServerName)
if ($Other) {
    if (-not $OtherServer -and -not ($ServerName -eq $LastName -and $ServerNameDefault -eq $LastCalled)) {
        Die-Usage ((Msg 'w_other' @($ServerName, $ServerNameDefault)) + ' ' + (Msg 'e_other' @('-OtherServer')))
    }
    Warn (Msg 'w_other' @($ServerName, $ServerNameDefault))
}

if ($Wss) {
    if (-not $Cert -or -not $Key) { Die-Usage (Msg 'e_cert' @('-Cert', '-Key')) }
    foreach ($f in @($Cert, $Key)) {
        if (-not (Test-Path -LiteralPath $f -PathType Leaf)) { Die-Usage (Msg 'e_file' @($f)) }
        if ($f -match '"') { Die-Usage (Msg 'e_path' @($f)) }
    }
    $Cert = Abs-Path $Cert
    $Key = Abs-Path $Key
}

$EnvDst = Join-Path $StateDir 'backend.env'
if ($HasBackend) {
    if ($EnvFile) {
        if (-not (Test-Path -LiteralPath $EnvFile -PathType Leaf)) { Die-Usage (Msg 'e_file' @($EnvFile)) }
        $EnvFile = Abs-Path $EnvFile
        $envText = [System.IO.File]::ReadAllText($EnvFile)
        foreach ($n in $Required) {
            if ($envText -notmatch ('(?m)^\s*' + [regex]::Escape($n) + '\s*=')) { Die-Usage (Msg 'e_secrets' @(($Required -join ', '))) }
        }
    } elseif (Test-Path -LiteralPath $EnvDst) {
        $EnvFile = ''
    } elseif ($Required.Count -gt 0) {
        Die-Usage (Msg 'e_secrets' @(($Required -join ', ')))
    }
}

# ---- the system ----
Say (Msg 's_check')
$principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { Err (Msg 'e_admin'); exit 1 }
$NginxExe = $null
foreach ($c in @((Join-Path $Prefix 'nginx.exe'), (Join-Path $NginxDir 'nginx.exe'))) { if (Test-Path -LiteralPath $c -PathType Leaf) { $NginxExe = $c; break } }
if (-not $NginxExe) { $g = Get-Command nginx.exe -ErrorAction SilentlyContinue; if ($g) { $NginxExe = $g.Source } }
if (-not $NginxExe) { Err (Msg 'e_tool' @('nginx.exe')); exit 1 }
$Here = Split-Path -Parent $MyInvocation.MyCommand.Path
$ZipPath = Join-Path $Here $Zip
if (-not (Test-Path -LiteralPath $ZipPath -PathType Leaf)) { Err (Msg 'e_zip' @($Zip)); exit 1 }
if ((Get-FileHash -Algorithm SHA256 -LiteralPath $ZipPath).Hash.ToLower() -ne $ZipSha256) { Err (Msg 'e_hash' @($Zip)); exit 1 }

$Update = $false
if ($HasBackend) {
    $Update = [bool](Get-Service -Name $Service -ErrorAction SilentlyContinue)
    if (-not $Update -and (Test-Port $ListenHost $Port)) { Err (Msg 'e_port' @($Port)); exit 1 }
} elseif (Test-Path -LiteralPath $StateFile) { $Update = $true }

$Work = Join-Path ([System.IO.Path]::GetTempPath()) ("$Slug-install-" + [guid]::NewGuid().ToString('N'))
$Utf8 = New-Object System.Text.UTF8Encoding($false)
try {
    Step (Msg 's_extract')
    New-Item -ItemType Directory -Path $Work | Out-Null
    Expand-Archive -LiteralPath $ZipPath -DestinationPath (Join-Path $Work 'pkg') -Force
    $Pkg = Join-Path $Work 'pkg'
    if ($Serves -ne 'mobile' -and -not (Test-Path -LiteralPath (Join-Path $Pkg 'web\index.html'))) { throw (Msg 'e_file' @('web\index.html')) }
    if ($HasBackend) {
        if (-not (Test-Path -LiteralPath (Join-Path $Pkg "bin\$Exe"))) { throw (Msg 'e_file' @("bin\$Exe")) }
        if (-not (Test-Path -LiteralPath (Join-Path $Pkg 'backend.toml'))) { throw (Msg 'e_file' @('backend.toml')) }
        # The package names no server (spec 119): the page's address and the Backend's allowed origin get this one's.
        $utf8 = New-Object System.Text.UTF8Encoding $false
        $texts = @(Get-ChildItem -LiteralPath (Join-Path $Pkg 'web') -Recurse -File -ErrorAction SilentlyContinue | Where-Object { @('.json', '.html', '.htm', '.js', '.css', '.txt', '') -contains $_.Extension })
        $texts += Get-Item -LiteralPath (Join-Path $Pkg 'backend.toml')
        foreach ($t in $texts) {
            $text = [System.IO.File]::ReadAllText($t.FullName)
            if ($text.Contains($Placeholder)) { [System.IO.File]::WriteAllText($t.FullName, $text.Replace($Placeholder, $PageHost), $utf8) }
        }
    }

    # A folder of this package replaces the one of the last run; the old one is kept until the end.
    function Swap-Dir([string]$new, [string]$target) {
        $prev = "$target.prev"
        if (Test-Path -LiteralPath $prev) { Remove-Item -LiteralPath $prev -Recurse -Force }
        if (Test-Path -LiteralPath $target) {
            Rename-Item -LiteralPath $target -NewName (Split-Path $prev -Leaf)
            Add-Undo ({ if (Test-Path -LiteralPath $target) { Remove-Item -LiteralPath $target -Recurse -Force }; Rename-Item -LiteralPath $prev -NewName (Split-Path $target -Leaf) }.GetNewClosure())
        } else {
            Add-Undo ({ if (Test-Path -LiteralPath $target) { Remove-Item -LiteralPath $target -Recurse -Force } }.GetNewClosure())
        }
        Copy-Item -LiteralPath $new -Destination $target -Recurse
    }
    # A folder that holds the records of the application is only ever seeded: never replaced, never emptied.
    $Fresh = New-Object System.Collections.Generic.List[string]
    function Seed-Dir([string]$from, [string]$target) {
        if (Test-Path -LiteralPath $target) { return }
        $parent = Split-Path $target -Parent
        if (-not (Test-Path -LiteralPath $parent)) {
            New-Item -ItemType Directory -Path $parent | Out-Null
            Add-Undo ({ Remove-Item -LiteralPath $parent -Force -ErrorAction SilentlyContinue }.GetNewClosure())
        }
        if (Test-Path -LiteralPath $from) { Copy-Item -LiteralPath $from -Destination $target -Recurse } else { New-Item -ItemType Directory -Path $target | Out-Null }
        Add-Undo ({ Remove-Item -LiteralPath $target -Recurse -Force -ErrorAction SilentlyContinue }.GetNewClosure())
        $script:Fresh.Add($target)
    }

    # ---- the files ----
    Step (Msg 's_files')
    if (-not (Test-Path -LiteralPath $InstallDir)) {
        New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
        Add-Undo ({ Remove-Item -LiteralPath $InstallDir -Force -ErrorAction SilentlyContinue }.GetNewClosure())
    }
    $svc = $null
    if ($HasBackend) {
        $svc = Get-Service -Name $Service -ErrorAction SilentlyContinue
        if ($svc -and $svc.Status -ne 'Stopped') {
            Stop-Service -Name $Service -Force
            $svc.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(60))
            Add-Undo ({ Start-Service -Name $Service -ErrorAction SilentlyContinue }.GetNewClosure())
        }
    }
    if ($Serves -ne 'mobile') {
        Swap-Dir (Join-Path $Pkg 'web') (Join-Path $InstallDir 'web')
    } elseif (Test-Path -LiteralPath (Join-Path $InstallDir 'web')) {
        # An earlier package of this application installed a page: this one has none.
        $oldWeb = Join-Path $InstallDir 'web'
        if (Test-Path -LiteralPath "$oldWeb.prev") { Remove-Item -LiteralPath "$oldWeb.prev" -Recurse -Force }
        Rename-Item -LiteralPath $oldWeb -NewName 'web.prev'
        Add-Undo ({ Rename-Item -LiteralPath "$oldWeb.prev" -NewName 'web' }.GetNewClosure())
    }
    foreach ($f in @(Get-ChildItem -LiteralPath $Pkg -File | Where-Object { $_.Name -like 'LICENSE*' -or $_.Name -like 'NOTICE*' })) {
        $dst = Join-Path $InstallDir $f.Name
        # An update that fails puts the last run's file back.
        if (Test-Path -LiteralPath $dst) {
            $was = [System.IO.File]::ReadAllBytes($dst)
            Add-Undo ({ [System.IO.File]::WriteAllBytes($dst, $was) }.GetNewClosure())
        } else {
            Add-Undo ({ Remove-Item -LiteralPath $dst -Force -ErrorAction SilentlyContinue }.GetNewClosure())
        }
        Copy-Item -LiteralPath $f.FullName -Destination $dst -Force
    }

    if ($HasBackend) {
        Swap-Dir (Join-Path $Pkg 'bin') (Join-Path $InstallDir 'bin')
        # The insights this package deploys (spec 117 T59) replace the last run's; a package with none takes them away.
        $pkgInsights = Join-Path $Pkg 'insights'
        $insights = Join-Path $InstallDir 'insights'
        if (Test-Path -LiteralPath $pkgInsights) {
            Swap-Dir $pkgInsights $insights
        } elseif (Test-Path -LiteralPath $insights) {
            $insightsPrev = "$insights.prev"
            if (Test-Path -LiteralPath $insightsPrev) { Remove-Item -LiteralPath $insightsPrev -Recurse -Force }
            Rename-Item -LiteralPath $insights -NewName (Split-Path $insightsPrev -Leaf)
            Add-Undo ({ Rename-Item -LiteralPath $insightsPrev -NewName (Split-Path $insights -Leaf) }.GetNewClosure())
        }

        $toml = Join-Path $InstallDir 'backend.toml'
        $newToml = Join-Path $Pkg 'backend.toml'
        if (Test-Path -LiteralPath $toml) {
            $tomlPrev = Join-Path $Work 'toml.prev'
            Copy-Item -LiteralPath $toml -Destination $tomlPrev -Force
            Add-Undo ({ Copy-Item -LiteralPath $tomlPrev -Destination $toml -Force }.GetNewClosure())
            if ((Get-FileHash -LiteralPath $toml).Hash -ne (Get-FileHash -LiteralPath $newToml).Hash) {
                $bak = "$toml." + (Get-Date -Format 'yyyyMMddHHmmss') + '.bak'
                Copy-Item -LiteralPath $toml -Destination $bak
                Warn (Msg 'w_toml' @($bak))
            }
        } else {
            Add-Undo ({ Remove-Item -LiteralPath $toml -Force -ErrorAction SilentlyContinue }.GetNewClosure())
        }
        Copy-Item -LiteralPath $newToml -Destination $toml -Force
        # Where the databases are is the operator's to say (BUG-032): the installed file stays, and this package's goes beside it.
        $sql = Join-Path $InstallDir 'sql-connections.toml'
        $newSql = Join-Path $Pkg 'sql-connections.toml'
        if (Test-Path -LiteralPath $newSql) {
            if (-not (Test-Path -LiteralPath $sql)) {
                Add-Undo ({ Remove-Item -LiteralPath $sql -Force -ErrorAction SilentlyContinue }.GetNewClosure())
                Copy-Item -LiteralPath $newSql -Destination $sql
            } elseif ((Get-FileHash -LiteralPath $sql).Hash -ne (Get-FileHash -LiteralPath $newSql).Hash) {
                Copy-Item -LiteralPath $newSql -Destination "$sql.new" -Force
                Warn (Msg 'w_sql' @("$sql.new"))
            }
        }

        Seed-Dir (Join-Path $Pkg 'data') (Join-Path $InstallDir 'data')
        if ($HasKb) { Seed-Dir (Join-Path $Pkg 'assets\KB') (Join-Path $InstallDir 'assets\KB') }

        foreach ($d in @($StateDir, $LogDir)) {
            if (-not (Test-Path -LiteralPath $d)) {
                New-Item -ItemType Directory -Path $d -Force | Out-Null
                Add-Undo ({ Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction SilentlyContinue }.GetNewClosure())
                # What is made in the state folder is born readable by SYSTEM and the administrators only: the secrets are never open, not even for a moment.
                if ($d -eq $StateDir) { Must-Native 'icacls.exe' @($d, '/inheritance:r', '/grant:r', '*S-1-5-18:(OI)(CI)(F)', '*S-1-5-32-544:(OI)(CI)(F)') }
            }
        }
        # The secrets: a file only the service's account, SYSTEM and the administrators can read; one the operator gives replaces the last.
        if (Test-Path -LiteralPath $EnvDst) {
            $envPrev = Join-Path $Work 'env.prev'
            Copy-Item -LiteralPath $EnvDst -Destination $envPrev -Force
            Add-Undo ({ Copy-Item -LiteralPath $envPrev -Destination $EnvDst -Force }.GetNewClosure())
        } else {
            Add-Undo ({ Remove-Item -LiteralPath $EnvDst -Force -ErrorAction SilentlyContinue }.GetNewClosure())
        }
        if ($EnvFile) { Copy-Item -LiteralPath $EnvFile -Destination $EnvDst -Force }
        elseif (-not (Test-Path -LiteralPath $EnvDst)) { [System.IO.File]::WriteAllText($EnvDst, '', $Utf8) }

        # ---- the service ----
        Step (Msg 's_service')
        $exePath = Join-Path $InstallDir "bin\$Exe"
        $binPath = '"{0}" --service --service-name {1} --config "{2}" --env-file "{3}" --log-file "{4}"' -f $exePath, $Service, (Join-Path $InstallDir 'backend.toml'), $EnvDst, (Join-Path $LogDir 'backend.log')
        if (-not $svc) {
            New-Service -Name $Service -BinaryPathName $binPath -DisplayName $Project -StartupType Automatic | Out-Null
            Add-Undo ({ Stop-Service -Name $Service -Force -ErrorAction SilentlyContinue; Run-Native 'sc.exe' @('delete', $Service) | Out-Null }.GetNewClosure())
        } else {
            $cim = Get-CimInstance -ClassName Win32_Service -Filter ("Name='{0}'" -f $Service)
            $oldPath = $cim.PathName
            Add-Undo ({ Get-CimInstance -ClassName Win32_Service -Filter ("Name='{0}'" -f $Service) | Invoke-CimMethod -MethodName Change -Arguments @{ PathName = $oldPath } | Out-Null }.GetNewClosure())
            $cim | Invoke-CimMethod -MethodName Change -Arguments @{ PathName = $binPath } | Out-Null
        }
        $account = "NT SERVICE\$Service"
        Must-Native 'sc.exe' @('config', $Service, 'obj=', $account)
        Must-Native 'sc.exe' @('sidtype', $Service, 'unrestricted')
        Must-Native 'sc.exe' @('failure', $Service, 'reset=', '86400', 'actions=', 'restart/5000/restart/10000/restart/30000')
        Must-Native 'sc.exe' @('description', $Service, ($Project -replace '"', ''))
        # Only the service's account may write where the application keeps its records, and only it, SYSTEM and the administrators read the secrets.
        foreach ($d in @((Join-Path $InstallDir 'data'), (Join-Path $InstallDir 'assets\KB'), $LogDir)) {
            if (Test-Path -LiteralPath $d) {
                $a = @($d, '/grant', ('{0}:(OI)(CI)M' -f $account))
                if ($Fresh -contains $d) { $a += '/T' }
                Must-Native 'icacls.exe' $a
            }
        }
        Must-Native 'icacls.exe' @($StateDir, '/grant', ('{0}:(R)' -f $account))
        Must-Native 'icacls.exe' @($EnvDst, '/inheritance:r', '/grant:r', '*S-1-5-18:(F)', '*S-1-5-32-544:(F)', ('{0}:(R)' -f $account))

        try { Start-Service -Name $Service } catch { throw (Msg 'e_start' @((Join-Path $LogDir 'backend.log'))) }
        Step (Msg 's_wait' @($Port))
        $waited = 0
        while (-not (Test-Port $ListenHost $Port)) {
            $waited++
            if ($waited -gt 60) { throw (Msg 'e_start' @((Join-Path $LogDir 'backend.log'))) }
            Start-Sleep -Seconds 1
        }
    }

    # ---- nginx ----
    Step (Msg 's_site')
    # The include lines of the http block that name a folder with a wildcard: the folder nginx already reads sites from.
    function Find-SiteDir {
        $inHttp = $false
        $depth = 0
        foreach ($raw in (Get-Content -LiteralPath $Conf)) {
            $line = $raw -replace '#.*$', ''
            if (-not $inHttp) {
                if ($line -match '^\s*http\s*\{') { $inHttp = $true; $depth = 1 }
                continue
            }
            if ($depth -eq 1 -and $line -match '^\s*include\s+([^;]+?)\s*;') {
                $pat = $Matches[1].Trim('"').Replace('/', '\')
                if ($pat -match '\*') {
                    if (-not [System.IO.Path]::IsPathRooted($pat)) { $pat = Join-Path $ConfDir $pat }
                    $leaf = Split-Path $pat -Leaf
                    $dir = Split-Path $pat -Parent
                    if (($leaf -eq '*.conf' -or $leaf -eq '*') -and (Test-Path -LiteralPath $dir -PathType Container)) { return $dir }
                }
            }
            $depth += ([regex]::Matches($line, '\{')).Count - ([regex]::Matches($line, '\}')).Count
            if ($depth -le 0) { $inHttp = $false }
        }
        return $null
    }
    $SiteDir = Find-SiteDir
    if ($SiteDir) {
        $SiteFile = Join-Path $SiteDir "$Slug.conf"
    } else {
        # No folder of sites to put it in: one include line, marked, right after `http {`.
        $SiteFile = Join-Path $ConfDir "$Slug.conf"
        $mark = "# ${Slug}: added by its install script"
        $confText = [System.IO.File]::ReadAllText($Conf)
        if (-not $confText.Contains($mark)) {
            if ($confText -notmatch '(?m)^[ \t]*http[ \t]*\{') { throw (Msg 'e_no_http' @($Conf)) }
            $confBak = "$Conf.$Slug.bak"
            if (-not (Test-Path -LiteralPath $confBak)) { Copy-Item -LiteralPath $Conf -Destination $confBak }
            $confPrev = Join-Path $Work 'nginx.conf.prev'
            Copy-Item -LiteralPath $Conf -Destination $confPrev -Force
            Add-Undo ({ Copy-Item -LiteralPath $confPrev -Destination $Conf -Force }.GetNewClosure())
            $inc = ('    include "' + (Fwd $SiteFile) + '"; ' + $mark).Replace('$', '$$')
            $re = New-Object System.Text.RegularExpressions.Regex('(?m)^([ \t]*http[ \t]*\{[^\r\n]*)(\r?\n)')
            $confNew = $re.Replace($confText, ('${1}${2}' + $inc + '${2}'), 1)
            [System.IO.File]::WriteAllText($Conf, $confNew, $Utf8)
        }
    }
    $site = $SiteTemplate.Replace($Placeholder, $PageHost).Replace('@SERVER_NAME@', $ServerName).Replace('@WEB_ROOT@', (Fwd (Join-Path $InstallDir 'web'))).Replace('@CERT@', (Fwd $Cert)).Replace('@KEY@', (Fwd $Key))
    if (Test-Path -LiteralPath $SiteFile) {
        $sitePrev = Join-Path $Work 'site.prev'
        Copy-Item -LiteralPath $SiteFile -Destination $sitePrev -Force
        Add-Undo ({ Copy-Item -LiteralPath $sitePrev -Destination $SiteFile -Force }.GetNewClosure())
    } else {
        Add-Undo ({ Remove-Item -LiteralPath $SiteFile -Force -ErrorAction SilentlyContinue }.GetNewClosure())
    }
    [System.IO.File]::WriteAllText($SiteFile, $site, $Utf8)

    Step (Msg 's_test')
    $nginxArgs = @('-p', (Fwd $Prefix), '-c', (Fwd $Conf))
    $t = Run-Native $NginxExe (@('-t') + $nginxArgs)
    if ($t.Code -ne 0) { Err $t.Output; throw (Msg 'e_nginx') }

    Step (Msg 's_reload')
    $r = Run-Native $NginxExe ($nginxArgs + @('-s', 'reload'))
    if ($r.Code -ne 0) { Warn (Msg 'w_nginx_stopped') }

    # ---- what the next run starts from ----
    if (-not (Test-Path -LiteralPath $StateDir)) { New-Item -ItemType Directory -Path $StateDir -Force | Out-Null }
    $state = @("NGINX=$NginxDir", "INSTALL_DIR=$InstallDir", "SERVER_NAME=$ServerName")
    if ($Cert) { $state += "CERT=$Cert" }
    if ($Key) { $state += "KEY=$Key" }
    if ($Other) { $state += "APPLICATION_CALLS=$ServerNameDefault" }
    [System.IO.File]::WriteAllText($StateFile, (($state -join "`r`n") + "`r`n"), $Utf8)
    foreach ($p in @((Join-Path $InstallDir 'web.prev'), (Join-Path $InstallDir 'bin.prev'), (Join-Path $InstallDir 'insights.prev'))) { if (Test-Path -LiteralPath $p) { Remove-Item -LiteralPath $p -Recurse -Force -ErrorAction SilentlyContinue } }

    if ($Update) { Say (Msg 'done_update') } else { Say (Msg 'done') }
    $scheme = if ($Wss) { 'https' } else { 'http' }
    $address = $scheme + '://' + ($ServerName -split ' ')[0] + '/'
    # A package with no site: what the application calls.
    if ($Serves -ne 'site') { $address = 'wss://' + ($ServerName -split ' ')[0] + '/ws' }
    Write-Host (Msg 'd_address' @($address))
    Write-Host (Msg 'd_installed' @($InstallDir))
    if ($HasBackend) {
        Write-Host (Msg 'd_service' @($Service))
        Write-Host (Msg 'd_status' @("Get-Service $Service"))
        Write-Host (Msg 'd_log' @("Get-Content -Wait '" + (Join-Path $LogDir 'backend.log') + "'"))
    }
} catch {
    Err (Msg 'e_failed' @($Step))
    Err $_.Exception.Message
    Invoke-Rollback
    exit 1
} finally {
    if (Test-Path -LiteralPath $Work) { Remove-Item -LiteralPath $Work -Recurse -Force -ErrorAction SilentlyContinue }
}
exit 0
"##;

#[cfg(test)]
mod tests {
    use super::super::tests::sample;
    use super::super::{Lang, TargetOs};

    /// The script without its messages, its usage text and its header comments (the project's name is there): what is left is ASCII.
    fn non_ascii_only_in_words(text: &str) -> bool {
        let mut skip_until: Option<&str> = None;
        for line in text.trim_start_matches('\u{feff}').lines() {
            if let Some(end) = skip_until {
                if line == end {
                    skip_until = None;
                }
                continue;
            }
            match line {
                "$M = @{" => skip_until = Some("}"),
                "$Usage = @'" => skip_until = Some("'@"),
                l if l.starts_with('#') && !l.starts_with("#Requires") => {}
                l => {
                    if !l.is_ascii() {
                        return false;
                    }
                }
            }
        }
        true
    }

    #[test]
    fn the_windows_script_has_what_the_system_needs() {
        let started = std::time::Instant::now();
        let mut n = 0;
        for lang in Lang::ALL {
            for (wss, backend) in [(true, true), (false, true), (false, false)] {
                let i = sample(TargetOs::Windows, lang, wss, backend);
                let t = i.script();
                assert!(t.starts_with('\u{feff}'), "a byte-order mark, so PowerShell 5.1 reads the messages as UTF-8");
                assert!(t.contains("[CmdletBinding()]") && t.contains("#Requires -Version 5.1"));
                assert!(t.contains("[Parameter(Position = 0)][string]$NginxDir = ''"), "the nginx folder is the first parameter");
                assert!(t.contains("if (-not $NginxDir -and -not $Questions) { Die-Usage (Msg 'e_no_nginx') }"), "and the only one that is required, unless the script asks (spec 118 R8)");
                assert!(!t.to_ascii_lowercase().contains("cobolt"), "a build-only crate name in the script");
                assert!(t.contains(&format!("$ZipSha256 = '{}'", "0".repeat(64))));
                assert!(non_ascii_only_in_words(&t), "{lang:?}: a non-ASCII character outside the messages");
                assert_eq!(t.matches("$SiteTemplate = @'\n").count(), 1);
                assert!(t.contains("@SERVER_NAME@") && t.contains("@WEB_ROOT@"));
                // Every `@'` here-string closes at the start of a line.
                assert_eq!(t.matches("@'\n").count(), t.matches("\n'@\n").count(), "unbalanced here-strings");
                if backend {
                    for needle in ["New-Service -Name $Service", "'sidtype', $Service, 'unrestricted'", "'actions=', 'restart/5000/restart/10000/restart/30000'", "'*S-1-5-18:(F)', '*S-1-5-32-544:(F)'", "NT SERVICE\\$Service", "--service --service-name"] {
                        assert!(t.contains(needle), "{needle}");
                    }
                }
                n += 1;
            }
        }
        println!("install.ps1: {n} scripts (6 languages x 3 shapes) checked as text in {} ms; not parsed by PowerShell here (no pwsh on this machine)", started.elapsed().as_millis());
    }

    /// Spec 118 AC6 (R6, R7, R9), as text: there is no PowerShell on the machines that run these tests. The questions are asked
    /// only with no parameter in a window a person sees; the elevated run gets the answers as parameters, encoded; the window
    /// that asked waits for it, and the secrets file is removed in every case; the launcher starts the script beside it.
    #[test]
    fn the_windows_questions_elevate_with_the_answers_and_the_launcher_starts_the_script() {
        let mut checks = 0;
        for lang in Lang::ALL {
            let t = sample(TargetOs::Windows, lang, true, true).script();
            for needle in [
                "$Questions = ($PSBoundParameters.Count -eq 0) -and [Environment]::UserInteractive -and -not [Console]::IsInputRedirected",
                "if (-not $NginxDir -and -not $Questions) { Die-Usage (Msg 'e_no_nginx') }",
                "if ($Questions) { Ask-All }",
                "Read-Host -Prompt $prompt -AsSecureString",
                "' -NginxDir ' + (Q $script:NginxDir) + ' -InstallDir ' + (Q $script:InstallDir) + ' -ServerName ' + (Q $script:ServerName)",
                "' -Cert ' + (Q $script:Cert) + ' -Key ' + (Q $script:Key)",
                "' -EnvFile ' + (Q $envTmp)",
                "[System.Text.Encoding]::Unicode.GetBytes($cmd)",
                "-Verb RunAs -ArgumentList @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-EncodedCommand', $enc) -Wait -PassThru",
                "finally {\n        if ($envTmp) { Remove-Item -LiteralPath $envTmp -Force -ErrorAction SilentlyContinue }",
                "'NGINX' { if (-not $NginxDir) { $NginxDir = $v } }",
                "$state = @(\"NGINX=$NginxDir\"",
            ] {
                assert!(t.contains(needle), "{lang:?}: {needle}");
                checks += 1;
            }
            // The questions come after the defaults of the last run, and before anything is checked.
            let (defaults, ask, check) = (t.find("if (-not $ServerName) { $ServerName = $ServerNameDefault }").unwrap(), t.find("if ($Questions) { Ask-All }").unwrap(), t.find("Test-Path -LiteralPath $NginxDir -PathType Container").unwrap());
            assert!(defaults < ask && ask < check, "{lang:?}: the order");
            assert!(non_ascii_only_in_words(&t), "{lang:?}: a non-ASCII character outside the messages");
            checks += 2;
        }
        let (name, cmd) = sample(TargetOs::Windows, Lang::Ja, true, true).launcher().expect("Windows has a launcher");
        assert_eq!(name, "PowerOficina-install.cmd");
        assert!(cmd.is_ascii() && cmd.ends_with("\r\n") && !cmd.replace("\r\n", "").contains('\n'), "ASCII with CRLF line ends");
        assert!(cmd.starts_with("@echo off\r\n") && cmd.contains("powershell.exe -NoProfile -ExecutionPolicy Bypass -File \"%~dp0PowerOficina-install.ps1\""));
        checks += 3;
        println!("install.ps1 questions and install.cmd: {checks} checks as text, 0 failed (not run by PowerShell here)");
    }

    #[test]
    fn a_name_with_quotes_stays_inside_its_string() {
        let mut i = sample(TargetOs::Windows, Lang::En, true, true);
        i.project = "Bob's \"shop\" $(calc)";
        let t = i.script();
        assert!(t.contains("$Project = 'Bob''s \"shop\" $(calc)'"), "a single quote is doubled and nothing is interpolated");
        assert_eq!(i.folder_name(), "Bob's -shop- $(calc)");
        assert!(t.contains("$FolderName = 'Bob''s -shop- $(calc)'"));
    }

    #[test]
    fn the_folder_name_is_one_a_path_can_hold() {
        let mut i = sample(TargetOs::Windows, Lang::En, true, true);
        for (project, want) in [("Power Oficina", "Power Oficina"), ("a/b:c", "a-b-c"), ("  trailing. ", "trailing"), ("***", "power-oficina")] {
            i.project = project;
            assert_eq!(i.folder_name(), want, "{project}");
        }
    }

    /// Spec 119 (checked as text: no PowerShell here): the Windows installer suggests this computer's name, refuses no
    /// name and a wildcard, writes the name in place of the stand-in host in the page's text files, `backend.toml` and the
    /// nginx site, and never edits a file it does not read as text.
    #[test]
    fn the_windows_installer_asks_the_server_and_writes_it_in_place_of_the_stand_in() {
        let mut i = crate::install::tests::sample(TargetOs::Windows, Lang::En, true, true);
        i.server_name = String::new();
        let t = i.script();
        for must in [
            "$Placeholder = 'prc-server.invalid'",
            "if (-not $script:ServerName) { $script:ServerName = [System.Net.Dns]::GetHostName() }",
            "if (-not $ServerName) { Die-Usage (Msg 'e_server' @('-ServerName')) }",
            "if ($HasBackend -and ($PageHost -eq '_' -or $PageHost.Contains('*'))) { Die-Usage (Msg 'e_host' @($PageHost)) }",
            "@('.json', '.html', '.htm', '.js', '.css', '.txt', '') -contains $_.Extension",
            "$text.Replace($Placeholder, $PageHost)",
            "$SiteTemplate.Replace($Placeholder, $PageHost)",
        ] {
            assert!(t.contains(must), "the Windows installer holds {must}");
        }
        let (ask, check) = (t.find("Ask (Msg 'q_server')").unwrap(), t.find("Msg 'e_server'").unwrap());
        assert!(ask < check, "the question comes before the unattended check");
        // 2.1.95: the name is written in lowercase, as a browser sends it, before the page's host is taken from it.
        let (lower, page) = (t.find("$ServerName = $ServerName.ToLowerInvariant()").expect("the name is lowercased"), t.find("$PageHost = ").unwrap());
        assert!(t.find("Msg 'e_name'").unwrap() < lower && lower < page, "lowercased after the check and before the page host");
    }

    /// Spec 127 R5, R7 (checked as text: no PowerShell here): a mobile application's installer compares the server's name
    /// with the one the application calls before it changes anything, takes `-OtherServer` as the yes, remembers the pair,
    /// needs no page in the package and takes away the one an earlier package installed.
    #[test]
    fn the_windows_installer_of_a_mobile_application_asks_about_another_server() {
        for lang in Lang::ALL {
            let mut i = crate::install::tests::sample(TargetOs::Windows, lang, true, true);
            i.serves = super::super::Serves::Mobile;
            let t = i.script();
            for must in [
                "[switch]$OtherServer",
                "$Serves = 'mobile'",
                "$ServerNameDefault = 'oficina.example.com'",
                "$Other = -not (Calls-This $ServerName)",
                "'APPLICATION_CALLS' { $LastCalled = $v }",
                "$state += \"APPLICATION_CALLS=$ServerNameDefault\"",
                "if (-not (Calls-This $script:ServerName)) { $cmd += ' -OtherServer' }",
                "if ($Serves -ne 'mobile' -and -not (Test-Path -LiteralPath (Join-Path $Pkg 'web\\index.html')))",
                "Rename-Item -LiteralPath $oldWeb -NewName 'web.prev'",
                "location / { return 404; }",
                "  -OtherServer",
            ] {
                assert!(t.contains(must), "{lang:?}: the Windows installer holds {must}");
            }
            assert!(!t.contains("@WEB_ROOT@\""), "{lang:?}: the site serves no folder");
            let (asked, first_change) = (t.find("$Other = -not").unwrap(), t.find("New-Item -ItemType Directory -Path $Work").unwrap());
            assert!(asked < first_change, "{lang:?}: before anything is changed");
        }
    }
}
