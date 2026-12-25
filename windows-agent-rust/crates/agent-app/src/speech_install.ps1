# Run in a private worker. Only pinned public speech assets are accepted.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$root = $env:SAYDESK_SPEECH_DIR
[void][IO.Directory]::CreateDirectory($root)
$model = $env:SAYDESK_MODEL
$hash = switch ($model) {
    'bengali' { '6ccc65d58a7915f8d9a6d3d45ec2d6d10c784bd2c7b40a5a6b053712040b51d1' }
    'base' { '60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe' }
    'small' { '1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b' }
    default { throw 'Unknown model' }
}
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
function Get-SpeechAsset($url, $expected, $path) {
    if ([IO.File]::Exists($path) -and (Get-FileHash -LiteralPath $path).Hash -eq $expected) { return }
    $temp = $path + '.' + [Guid]::NewGuid().ToString('N') + '.part'
    try {
        Invoke-WebRequest -Uri $url -UseBasicParsing -OutFile $temp -TimeoutSec 900
        if ((Get-FileHash -LiteralPath $temp).Hash -ne $expected) { throw 'Download verification failed' }
        if ([IO.File]::Exists($path)) { [IO.File]::Replace($temp, $path, $null) }
        else { [IO.File]::Move($temp, $path) }
    } finally {
        if ([IO.File]::Exists($temp)) { [IO.File]::Delete($temp) }
    }
}
$zip = [IO.Path]::Combine($root, 'whisper-b5907.zip')
Get-SpeechAsset 'https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip' 'ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b' $zip
$runtime = [IO.Path]::Combine($root, 'b5907')
if (![IO.File]::Exists([IO.Path]::Combine($runtime,'Release','whisper-cli.exe'))) {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $stage = [IO.Path]::Combine($root, [Guid]::NewGuid().ToString('N'))
    [IO.Compression.ZipFile]::ExtractToDirectory($zip, $stage)
    [IO.Directory]::Move($stage, $runtime)
}
$modelUrl = if ($model -eq 'bengali') {
    'https://huggingface.co/SayedShaun/bengali-whisper-medium-ggml/resolve/main/ggml-model-q4_0.bin'
} else {
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-$model.bin"
}
Get-SpeechAsset $modelUrl $hash ([IO.Path]::Combine($root, "$model.bin"))
