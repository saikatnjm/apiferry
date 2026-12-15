# Apiferry team server installer for Windows (64-bit). No admin needed.
#
#   irm https://saikatnjm.github.io/apiferry/install.ps1 | iex
#
# Downloads the latest release from GitHub, checks its SHA-256 against the release's SHA256SUMS,
# installs apiferry-server.exe to %LOCALAPPDATA%\Programs\Apiferry, adds that folder to your user
# PATH, adds "Apiferry Server" to the Start menu, and starts it in its own window. That window
# shows the address to open and the one-time setup code. Run it again to update.
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'   # the progress bar makes downloads very slow on PowerShell 5.1
    $repo = 'saikatnjm/apiferry'
    $file = 'apiferry-server-x86_64-pc-windows-msvc.exe'
    $url = if ($env:APIFERRY_URL) { $env:APIFERRY_URL } else { "https://github.com/$repo/releases/latest/download" }   # or an older release: .../releases/download/v0.2.11
    $dir = Join-Path $env:LOCALAPPDATA 'Programs\Apiferry'
    $exe = Join-Path $dir 'apiferry-server.exe'
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid())
    if (-not [Environment]::Is64BitOperatingSystem) { throw 'Apiferry needs 64-bit Windows.' }
    New-Item -ItemType Directory -Force -Path $tmp, $dir | Out-Null
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $running = @(Get-Process -Name 'apiferry-server' -ErrorAction SilentlyContinue).Count -gt 0

    try {
        Write-Host "> Downloading $file" -ForegroundColor Cyan
        try { Invoke-WebRequest "$url/$file" -OutFile "$tmp\apiferry-server.exe" -UseBasicParsing }
        catch { throw "Download failed. Check your internet connection. Releases: https://github.com/$repo/releases" }
        # Never install a file we couldn't check.
        try { Invoke-WebRequest "$url/SHA256SUMS" -OutFile "$tmp\SHA256SUMS" -UseBasicParsing }
        catch { throw "Couldn't download SHA256SUMS to check the file. Nothing was installed." }
        $line = Select-String -Path "$tmp\SHA256SUMS" -Pattern " \*?$([regex]::Escape($file))$" | Select-Object -First 1
        $want = if ($line) { $line.Line.Split(' ')[0].ToLower() } else { '' }
        $have = (Get-FileHash "$tmp\apiferry-server.exe" -Algorithm SHA256).Hash.ToLower()
        if (-not $want -or $want -ne $have) { throw 'Checksum mismatch: the download is damaged or was changed. Nothing was installed.' }
        Write-Host '> Checksum OK' -ForegroundColor Cyan

        # A running server locks its .exe, but it can be renamed: move it aside, then copy.
        Remove-Item "$exe.old" -Force -ErrorAction SilentlyContinue
        if (Test-Path $exe) { Rename-Item $exe 'apiferry-server.exe.old' -Force }
        Copy-Item "$tmp\apiferry-server.exe" $exe -Force
        Unblock-File $exe -ErrorAction SilentlyContinue
    } finally {
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    }

    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (($userPath -split ';') -notcontains $dir) {
        $newPath = if ($userPath) { "$($userPath.TrimEnd(';'));$dir" } else { $dir }
        [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
        $env:Path += ";$dir"
        Write-Host "> Added $dir to your PATH (new terminals pick it up)" -ForegroundColor Cyan
    }

    # Start menu shortcut, to start the server again later
    $menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'Apiferry Server.lnk'
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut($menu)
    $link.TargetPath = $exe
    $link.WorkingDirectory = $dir
    $link.Description = 'Apiferry team server'
    $link.Save()

    Write-Host "> Installed $exe" -ForegroundColor Green
    Write-Host ''
    if ($running) {
        Write-Host '  The server was already running. Close its window and start "Apiferry Server" from the'
        Write-Host '  Start menu to use the new version. Your data is kept.'
    } else {
        Start-Process -FilePath $exe -WorkingDirectory $dir
        Write-Host '  Apiferry server started in its own window. Keep that window open while your team uses it.'
        Write-Host ''
        Write-Host '  Next: open http://localhost:8080 on this computer and create the admin account (no code needed).'
        Write-Host '  From another computer, open the "team:" address shown in the server window and type the'
        Write-Host '  setup code shown there.'
    }
    Write-Host ''
    Write-Host '  Teammates on other PCs? Allow it through the firewall once (in an admin PowerShell):'
    Write-Host '    New-NetFirewallRule -DisplayName Apiferry -Direction Inbound -Protocol TCP -LocalPort 8080 -Action Allow'
    Write-Host '  Start it again later: "Apiferry Server" in the Start menu, or run  apiferry-server'
    Write-Host ''
    Write-Host '  Guide: https://saikatnjm.github.io/apiferry/install.html'
}
