# Apiferry server installer for Windows (64-bit). No admin needed.
#
#   irm https://saikatnjm.github.io/apiferry/install.ps1 | iex
#
# Downloads the latest release from GitHub, checks its SHA-256, installs to
# %LOCALAPPDATA%\Programs\Apiferry and adds that folder to your user PATH.
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'   # the progress bar makes downloads very slow on PowerShell 5.1
    $repo = 'saikatnjm/apiferry'
    $target = 'x86_64-pc-windows-msvc'
    $file = "apiferry-server-$target.exe"
    $url = "https://github.com/$repo/releases/latest/download"
    $dir = Join-Path $env:LOCALAPPDATA 'Programs\Apiferry'
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid())
    New-Item -ItemType Directory -Force -Path $tmp, $dir | Out-Null
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

    try {
        Write-Host "> Downloading $file" -ForegroundColor Cyan
        Invoke-WebRequest "$url/$file" -OutFile "$tmp\apiferry-server.exe" -UseBasicParsing
        try { Invoke-WebRequest "$url/SHA256SUMS" -OutFile "$tmp\SHA256SUMS" -UseBasicParsing }
        catch { throw "Couldn't download SHA256SUMS to check the file. Nothing was installed." }
        $sums = "$tmp\SHA256SUMS"
        if ($true) {
            $line = Select-String -Path $sums -Pattern " $([regex]::Escape($file))$" | Select-Object -First 1
            $want = if ($line) { $line.Line.Split(' ')[0] } else { '' }
            $have = (Get-FileHash "$tmp\apiferry-server.exe" -Algorithm SHA256).Hash.ToLower()
            if ($want -ne $have) { throw 'Checksum mismatch: the download is damaged or was changed. Nothing was installed.' }
            Write-Host '> Checksum OK' -ForegroundColor Cyan
        }
        # A running server locks its .exe, but it can be renamed: move it aside, then copy.
        $exe = "$dir\apiferry-server.exe"
        Remove-Item "$exe.old" -Force -ErrorAction SilentlyContinue
        if (Test-Path $exe) { Rename-Item $exe "apiferry-server.exe.old" -Force }
        Copy-Item "$tmp\apiferry-server.exe" $exe -Force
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

    Write-Host "> Installed $dir\apiferry-server.exe" -ForegroundColor Green
    Write-Host '  Updating? Restart the server to use the new version.'
    Write-Host ''
    Write-Host '  Start it:   apiferry-server'
    Write-Host '  Then open the address it prints and create the admin account (it also prints a setup code).'
    Write-Host '  Teammates on other PCs? Allow it through the firewall once (as admin):'
    Write-Host '    New-NetFirewallRule -DisplayName Apiferry -Direction Inbound -Protocol TCP -LocalPort 8080 -Action Allow'
    Write-Host ''
    Write-Host '  Guide: https://saikatnjm.github.io/apiferry/install.html'
}
