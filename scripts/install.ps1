# Apiferry desktop app installer for Windows (64-bit). No admin needed.
#
#   irm https://saikatnjm.github.io/apiferry/app.ps1 | iex
#
# Downloads the latest release from GitHub, checks its SHA-256 against the release's SHA256SUMS,
# installs Apiferry.exe to %LOCALAPPDATA%\Programs\Apiferry and adds Start menu and Desktop shortcuts.
# Run it again to update.
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'   # the progress bar makes downloads very slow on PowerShell 5.1
    $repo = 'saikatnjm/apiferry'
    $file = 'Apiferry-windows-x64.exe'
    $url = if ($env:APIFERRY_URL) { $env:APIFERRY_URL } else { "https://github.com/$repo/releases/latest/download" }
    $dir = Join-Path $env:LOCALAPPDATA 'Programs\Apiferry'
    $exe = Join-Path $dir 'Apiferry.exe'
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid())
    if (-not [Environment]::Is64BitOperatingSystem) { throw 'Apiferry needs 64-bit Windows.' }
    New-Item -ItemType Directory -Force -Path $tmp, $dir | Out-Null
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

    try {
        Write-Host "> Downloading $file" -ForegroundColor Cyan
        try { Invoke-WebRequest "$url/$file" -OutFile "$tmp\$file" -UseBasicParsing }
        catch { throw "Download failed. Check your internet connection. Releases: https://github.com/$repo/releases" }
        # Never install a file we couldn't check.
        try { Invoke-WebRequest "$url/SHA256SUMS" -OutFile "$tmp\SHA256SUMS" -UseBasicParsing }
        catch { throw "Couldn't download SHA256SUMS to check the file. Nothing was installed." }
        $line = Select-String -Path "$tmp\SHA256SUMS" -Pattern " \*?$([regex]::Escape($file))$" | Select-Object -First 1
        $want = if ($line) { $line.Line.Split(' ')[0].ToLower() } else { '' }
        $have = (Get-FileHash "$tmp\$file" -Algorithm SHA256).Hash.ToLower()
        if (-not $want -or $want -ne $have) { throw 'Checksum mismatch: the download is damaged or was changed. Nothing was installed.' }
        Write-Host '> Checksum OK' -ForegroundColor Cyan

        # An open app locks its .exe, but it can be renamed: move it aside, then copy.
        Remove-Item "$exe.old" -Force -ErrorAction SilentlyContinue
        if (Test-Path $exe) { Rename-Item $exe 'Apiferry.exe.old' -Force }
        Copy-Item "$tmp\$file" $exe -Force
        Unblock-File $exe -ErrorAction SilentlyContinue
    } finally {
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    }

    # Start menu and Desktop shortcuts, with the app's icon (the .exe has none of its own)
    $icon = Join-Path $dir 'apiferry.ico'
    try { Invoke-WebRequest 'https://saikatnjm.github.io/apiferry/assets/apiferry.ico' -OutFile $icon -UseBasicParsing } catch { }
    $shell = New-Object -ComObject WScript.Shell
    foreach ($place in 'Programs', 'Desktop') {
        $link = $shell.CreateShortcut((Join-Path ([Environment]::GetFolderPath($place)) 'Apiferry.lnk'))
        $link.TargetPath = $exe
        $link.WorkingDirectory = $dir
        if (Test-Path $icon) { $link.IconLocation = $icon }
        $link.Description = 'Apiferry API client'
        $link.Save()
    }

    Write-Host "> Installed $exe" -ForegroundColor Green
    Write-Host ''
    Write-Host '  Open "Apiferry" from the Start menu or the Desktop shortcut.'
    Write-Host '  Work alone with "This computer", or type your team server''s address.'
    Write-Host "  To remove it: delete $exe and the ""Apiferry"" shortcuts in the Start menu and on the Desktop. Your saved data is kept."
}
