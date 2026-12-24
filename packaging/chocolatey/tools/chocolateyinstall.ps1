$ErrorActionPreference = 'Stop'

$packageName = 'nextcloud-upload-tool'
$toolsDir    = "$(Split-Path -parent $MyInvocation.MyCommand.Definition)"
$version     = '0.2.1'
$url64       = "https://github.com/headhunter45/NextcloudUploadTool/releases/download/v$version/nut-x86_64-pc-windows-msvc.zip"
$checksum64  = '2b374b469e8560baf7442bcf67d4aae2628cc7e3f65264866ea6e3638dfaa6bb'

$packageArgs = @{
  packageName    = $packageName
  unzipLocation  = $toolsDir
  url64bit       = $url64
  checksum64     = $checksum64
  checksumType64 = 'sha256'
}

Install-ChocolateyZipPackage @packageArgs

