#!/usr/bin/env python3
"""Package the release and record the checks already completed; does not run tests."""
from pathlib import Path, PurePosixPath
import hashlib,shutil,subprocess,zipfile
root=Path(__file__).resolve().parents[2]
properties=dict(line.split('=',1) for line in (root/'gradle.properties').read_text().splitlines() if '=' in line and not line.startswith('#'))
version=properties['appVersionName'];dist=root/'dist';dist.mkdir(exist_ok=True)
raw=root/'app/build/outputs/apk/bundled/release/app-bundled-release.apk'
apk=dist/f'WhaleTalk-Android-{version}-arm64-v8a.apk'
if raw.resolve() != apk.resolve(): shutil.copyfile(raw,apk)
print('Release APK copied:',apk.name,apk.stat().st_size,flush=True)
archive=dist/f'WhaleTalk-Android-{version}-arm64-v8a.zip'
with zipfile.ZipFile(archive,'w',compression=zipfile.ZIP_DEFLATED,compresslevel=6,allowZip64=True) as z:z.write(apk,apk.name)
print('APK ZIP created:',archive.name,archive.stat().st_size,flush=True)
def sha(path):
 h=hashlib.sha256()
 with path.open('rb') as f:
  for block in iter(lambda:f.read(1024*1024),b''):h.update(block)
 return h.hexdigest()
source=dist/f'WhaleTalk-Android-{version}-source.zip'
names=subprocess.check_output(['git','ls-files','-z','--cached'],cwd=root).decode().split('\0')
count=0
with zipfile.ZipFile(source,'w',zipfile.ZIP_DEFLATED,compresslevel=6) as z:
 for name in sorted(set(filter(None,names))):
  parts=PurePosixPath(name).parts;p=root/name
  if set(parts).intersection({'.local','.git','.gradle','.kotlin','build','dist'}) or p.is_symlink() or not p.is_file():continue
  if name=='local.properties' or name.endswith(('.p12','.pfx','.jks','.keystore','.pem','.apk')):continue
  if name=='validation/current-ui.png':continue
  content=p.read_bytes()
  if any(marker in content for marker in [b'-----BEGIN '+b'PRIVATE KEY-----',b'-----BEGIN '+b'RSA PRIVATE KEY-----',b'-----BEGIN '+b'EC PRIVATE KEY-----']):raise RuntimeError('Private signing material must never be published')
  entry=zipfile.ZipInfo('BigFish-Android/'+name);entry.compress_type=zipfile.ZIP_DEFLATED
  entry.external_attr=(0o100755 if p.stat().st_mode & 0o111 else 0o100644)<<16
  z.writestr(entry,content);count+=1
print('Source archive created:',count,'files',flush=True)
items=[apk,archive,source]
(dist/f'WhaleTalk-{version}-SHA256.txt').write_text(''.join(sha(p)+'  '+p.name+'\n' for p in items),encoding='utf8')
