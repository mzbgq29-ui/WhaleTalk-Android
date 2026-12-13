#!/usr/bin/python3
"""Own the SnowLuma, local login desktop and QQ process groups as one service."""
import json, os, pathlib, secrets, shutil, signal, socket, subprocess, sys, time
QQ_LAYOUT_VERSION=2
ROOT=pathlib.Path('/manager/extensions/snowluma')
DESKTOP=pathlib.Path('/manager/extensions/desktop')
STATE=pathlib.Path('/persistent/snowluma')
RUNTIME=ROOT/'runtime'
QQ=ROOT/'qq'
children=[]
active_desktop=None
active_snow=None
active_qq=None
stopping=False

def stop(signum=None, frame=None):
    global stopping
    stopping=True

def atomic(path, value):
    path.parent.mkdir(parents=True,exist_ok=True)
    temporary=path.with_name(path.name+'.new')
    with open(temporary,'w') as f:
        os.fchmod(f.fileno(),0o600)
        json.dump(value,f,ensure_ascii=False,indent=2)
        f.flush(); os.fsync(f.fileno())
    os.replace(temporary,path)

def launch(args,env=None,cwd=None):
    child=subprocess.Popen(args,env=env,cwd=cwd,start_new_session=True)
    children.append(child)
    return child

def pgid_alive(pgid):
    if pgid is None:
        return False
    try:
        os.killpg(pgid, 0)
        return True
    except ProcessLookupError:
        return False
    except PermissionError:
        return True

def port_listening(port):
    try:
        with socket.create_connection(('127.0.0.1', int(port)), timeout=0.3):
            return True
    except OSError:
        return False

def stop_process(child, timeout=5.0):
    if child is None:
        return
    pid = getattr(child, 'pid', None)
    reaped = False
    if pid is not None:
        try: os.killpg(pid, signal.SIGTERM)
        except ProcessLookupError: pass
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if not reaped and child.poll() is not None:
            wait = getattr(child, 'wait', None)
            if callable(wait):
                try: wait(timeout=0.5)
                except Exception: pass
            reaped = True
        if pid is None:
            if reaped:
                break
        elif reaped and not pgid_alive(pid):
            break
        time.sleep(.1)
    if pid is not None and pgid_alive(pid):
        try: os.killpg(pid, signal.SIGKILL)
        except ProcessLookupError: pass
        kill_deadline = time.monotonic() + 1.5
        while pgid_alive(pid) and time.monotonic() < kill_deadline:
            if not reaped and child.poll() is not None:
                wait = getattr(child, 'wait', None)
                if callable(wait):
                    try: wait(timeout=0.5)
                    except Exception: pass
                reaped = True
            time.sleep(.05)
    if not reaped:
        wait = getattr(child, 'wait', None)
        if callable(wait):
            try: wait(timeout=2)
            except Exception: pass

def managed_qq():
    """Use the verified official package installed independently of the base guest.

    Existing guests intentionally survive APK upgrades. Selecting this managed
    tree therefore updates QQ for existing installations without resetting the
    Ubuntu image, account home, SnowLuma database or AstrBot configuration.
    """
    source=DESKTOP/'qq/opt/QQ'
    spec=json.loads((DESKTOP/'sources.json').read_text())['qq']
    marker=json.loads((DESKTOP/'qq.json').read_text())
    package=json.loads((source/'resources/app/package.json').read_text())
    if (marker.get('schemaVersion')!=1 or marker.get('version')!=spec['version'] or
            marker.get('archiveSHA256')!=spec['sha256'] or package.get('version')!=spec['version'] or
            package.get('main')!='./application.asar/app_launcher/index.js'):
        raise RuntimeError('QQ update is incomplete; restart the service to repair the bundled installation')
    if (not (source/'qq').is_file() or (source/'qq').is_symlink() or
            not (source/'resources/app/wrapper.node').is_file()):
        raise RuntimeError('The managed official QQ package is incomplete')
    return source

def prepare_ipc_directory():
    # PRoot rewrites AF_UNIX paths to Android's real app directory. The former
    # /manager/extensions/snowluma/qq-runtime path exceeds sun_path's limit
    # with our parallel-install ID. PRoot remaps such a bind to a temporary
    # file: direct connects can work, but SnowLuma's directory scan misses it.
    runtime=ROOT.parent.parent/'sl-ipc'
    runtime.mkdir(parents=True,exist_ok=True,mode=0o700)
    if runtime.is_symlink(): raise RuntimeError('SnowLuma IPC directory must be app-owned')
    runtime.chmod(0o700)
    # Test the translated kernel path, with a filename longer than the hook's
    # maximum PID socket name, before reporting a running QQ service.
    probe=runtime/('.check-'+secrets.token_hex(5)+'.control.sock')
    try:
        with socket.socket(socket.AF_UNIX,socket.SOCK_STREAM) as check:
            check.bind(str(probe))
            if probe.name not in os.listdir(runtime):
                raise OSError('Socket is hidden from directory discovery by PRoot path remapping')
    except OSError as failure:
        raise RuntimeError('SnowLuma local IPC socket could not be created; check the app private storage path') from failure
    finally:
        probe.unlink(missing_ok=True)
    return runtime


def isolate_hot_update(home, pinned, enabled):
    config = pathlib.Path(home)/'.config'/'QQ'/'versions'/'config.json'
    if not enabled or not config.is_file():
        return
    stamp = str(time.time_ns())
    try:
        data = json.loads(config.read_text())
        if not isinstance(data, dict):
            raise ValueError('Expected a JSON object')
    except (OSError, ValueError):
        corrupt = config.with_name('config.json.corrupt-' + stamp)
        try:
            shutil.copy2(config, corrupt)
        except OSError:
            config.replace(corrupt)
        atomic(config, {'curVersion': pinned, 'onErrorVersions': []})
        print(f'WhaleTalk: warning: recovered unreadable QQ version config; original saved as {corrupt.name}',
              file=sys.stderr, flush=True)
    else:
        current = str(data.get('curVersion') or data.get('currentVersion') or '')
        needs_pin = bool(current) and current != pinned
        stale_alias = current == pinned and 'currentVersion' in data and data['currentVersion'] != pinned
        if needs_pin or stale_alias:
            backup = config.with_name('config.json.whaletalk-backup-' + stamp)
            shutil.copy2(config, backup)
            if needs_pin:
                errors = data.get('onErrorVersions')
                if not isinstance(errors, list):
                    errors = []
                if current not in errors:
                    errors.append(current)
                data['onErrorVersions'] = errors
            data['curVersion'] = pinned
            if 'currentVersion' in data:
                data['currentVersion'] = pinned
            atomic(config, data)
            if needs_pin:
                print('WhaleTalk: isolated QQ hot-update '+current+' -> '+pinned+'; account data was not deleted', flush=True)

    def backup_time(path):
        stamp = path.name.rsplit('-', 1)[-1]
        # Older launchers used seconds and the Android guard uses milliseconds.
        scale = {10: 10**9, 13: 10**6, 19: 1}.get(len(stamp))
        if scale is not None and stamp.isascii() and stamp.isdecimal():
            return int(stamp) * scale
        return path.stat().st_mtime_ns

    backups = (path for path in config.parent.glob('config.json.whaletalk-backup-*') if path.is_file())
    backups = sorted(backups, key=backup_time, reverse=True)
    for backup in backups[5:]:
        backup.unlink(missing_ok=True)

def main():
    global active_desktop, active_snow, active_qq
    active_desktop = active_snow = active_qq = None
    STATE.mkdir(parents=True,exist_ok=True)
    qq=managed_qq()
    # Write a dedicated profile instead of modifying the user's optional desktop profile.
    profile=ROOT/'compat-profile.json'
    atomic(profile,dict(library=str(RUNTIME/'native/snowluma-linux-arm64.so'),symbol='snowluma_linux_hook_start_dynamic',waitModule='wrapper.node',delayMs=5000))
    signal.signal(signal.SIGTERM,stop); signal.signal(signal.SIGINT,stop); signal.signal(signal.SIGHUP,stop)
    manager=json.loads((STATE/'manager.json').read_text())
    geometry=manager.get('desktopGeometry','720x960')
    if geometry not in ('720x960','1280x800'): raise RuntimeError('Unsupported QQ desktop size')
    env=dict(os.environ,DISPLAY=':20',XAUTHORITY=str(DESKTOP/'Xauthority'),
             BIGFISH_DESKTOP_GEOMETRY=geometry,BIGFISH_NATIVE_VIEW='1')
    # The native hook and its JS watcher must use the same socket directory,
    # including discovery before a QQ PID's environment can be inspected.
    runtime=prepare_ipc_directory()
    env.update(SNOWLUMA_HOOK_RUNTIME_DIR=str(runtime),XDG_RUNTIME_DIR=str(runtime))
    # The desktop already validates Xauthority with xdpyinfo. A fresh token avoids
    # both stale readiness and a second stream of subprocesses under PRoot.
    token=secrets.token_hex(16)
    ready=DESKTOP/'display-ready'
    desktop=launch(['/bin/bash',str(DESKTOP/'desktop.sh')],env=dict(env,WHALETALK_DISPLAY_TOKEN=token))
    active_desktop=desktop
    deadline=time.monotonic()+30
    password=(STATE/'bootstrap-password').read_text().strip()
    port=manager['port']
    while True:
        if stopping:return 0
        if desktop.poll() is not None or time.monotonic()>deadline: raise RuntimeError('QQ login desktop failed to start')
        if ready.is_file() and ready.read_text()==token: break
        time.sleep(.05)
    snow_env=dict(env,SNOWLUMA_HOOK_AUTOLOAD='0',SNOWLUMA_WEBUI_HOST='127.0.0.1',SNOWLUMA_WEBUI_PORT=str(port),SNOWLUMA_WEBUI_BOOTSTRAP_PASSWORD=password,SNOWLUMA_ACCEPT_EULA='1',SNOWLUMA_ACCEPT_PRIVACY='1',SNOWLUMA_LOG_MAX_TOTAL_MB='128',SNOWLUMA_LOG_RETAIN_DAYS='3')
    snow_args=[str(DESKTOP/'guest-compat'),str(RUNTIME/'node'),str(RUNTIME/'index.mjs')]
    snow=launch(snow_args,env=snow_env,cwd=STATE)
    active_snow=snow
    home=STATE.parent/'home'
    for p in (home,home/'.config',home/'.cache',home/'.local/share'): p.mkdir(parents=True,exist_ok=True)
    lock_path=STATE/'qq-version-lock.json'
    lock=json.loads(lock_path.read_text()) if lock_path.is_file() else {}
    isolate_hot_update(home, json.loads((DESKTOP/'sources.json').read_text())['qq']['version'], lock.get('enabled', True))
    qq_env=dict(env,HOME=str(home),XDG_CONFIG_HOME=str(home/'.config'),XDG_CACHE_HOME=str(home/'.cache'),XDG_DATA_HOME=str(home/'.local/share'),XDG_RUNTIME_DIR=str(runtime),ASTRBOT_COMPAT_PROFILE=str(profile),ASTRBOT_COMPAT_SELF_MEMORY='1',ASTRBOT_COMPAT_INIT_TIMEOUT_MS='180000')
    # --password-store=basic lets Electron persist QQ auto-login credentials under PRoot/dbus-run-session without gnome-keyring.
    qq_proc=launch(['/usr/bin/dbus-run-session','--',str(DESKTOP/'guest-compat'),'--profile',str(qq/'qq'),'--no-sandbox','--password-store=basic','--disable-gpu','--disable-dev-shm-usage','--in-process-gpu','--disable-gpu-compositing','--disable-features=Vulkan'],env=qq_env,cwd=qq)
    active_qq=qq_proc
    bridge_restart_req=STATE/'restart-bridge.req'
    bridge_status_path=STATE/'bridge-status.json'
    bridge_restart_req.unlink(missing_ok=True)
    bridge_generation=1
    bridge_restart_times=[]

    def write_bridge_status(state, request_id=''):
        atomic(bridge_status_path, {
            'generation': bridge_generation,
            'requestId': request_id,
            'state': state,
            'updatedAtMs': int(time.time() * 1000),
        })

    write_bridge_status('ready')

    def restart_snow_bridge(reason, request_id=''):
        global active_snow
        nonlocal snow, bridge_generation, bridge_restart_times
        if stopping:
            return
        now=time.monotonic()
        bridge_restart_times=[t for t in bridge_restart_times if now-t<600]
        if len(bridge_restart_times)>=6:
            raise RuntimeError('SnowLuma bridge restarted too frequently within 10 minutes')
        bridge_restart_times.append(now)
        bridge_generation+=1
        write_bridge_status('restarting', request_id)
        print(reason, flush=True)
        stop_process(snow, timeout=5.0)
        if snow in children:
            children.remove(snow)
        active_snow=None
        port_deadline=time.monotonic()+4.0
        while not stopping and port_listening(port) and time.monotonic()<port_deadline:
            time.sleep(.1)
        if stopping:
            return
        replacement=launch(snow_args,env=snow_env,cwd=STATE)
        # Keep QQ at the end of children so shutdown always signals QQ first before Xvfb exits.
        if replacement in children and qq_proc in children:
            children.remove(replacement)
            children.insert(children.index(qq_proc), replacement)
        snow=replacement
        active_snow=replacement
        ready_deadline=time.monotonic()+10.0
        while not stopping and time.monotonic()<ready_deadline:
            if snow.poll() is not None or desktop.poll() is not None or qq_proc.poll() is not None:
                break
            if port_listening(port):
                break
            time.sleep(.2)
        if not stopping and snow.poll() is None:
            write_bridge_status('ready', request_id)

    print('WhaleTalk: SnowLuma ARM64 and bundled QQ '+json.loads((qq/'resources/app/package.json').read_text())['version']+' login desktop started',flush=True)
    while not stopping:
        if desktop.poll() is not None:
            raise RuntimeError('QQ login desktop exited with status '+str(desktop.returncode))
        if qq_proc.poll() is not None:
            raise RuntimeError('QQ process exited with status '+str(qq_proc.returncode))
        if bridge_restart_req.exists():
            try: request_id=bridge_restart_req.read_text().strip()[:64]
            except OSError: request_id=''
            bridge_restart_req.unlink(missing_ok=True)
            restart_snow_bridge('WhaleTalk: restarting SnowLuma bridge on request while keeping QQ online', request_id)
        elif snow.poll() is not None:
            exit_status=snow.returncode
            wait_until=time.monotonic()+2.0
            while not stopping and time.monotonic()<wait_until:
                if desktop.poll() is not None or qq_proc.poll() is not None:
                    break
                time.sleep(.2)
            if stopping:
                break
            if desktop.poll() is not None:
                raise RuntimeError('QQ login desktop exited with status '+str(desktop.returncode))
            if qq_proc.poll() is not None:
                raise RuntimeError('QQ process exited with status '+str(qq_proc.returncode))
            restart_snow_bridge('WhaleTalk: SnowLuma bridge exited with status '+str(exit_status)+'; restarting bridge while keeping QQ online')
        time.sleep(.3)
    return 0

def shutdown_all():
    # Staged shutdown: give QQ (and its entire process group beyond dbus-run-session)
    # up to 7s to flush while Xvfb/D-Bus stay alive, then stop SnowLuma bridge, then desktop last.
    ordered=[]
    for proc in (active_qq, active_snow, active_desktop):
        if proc is not None and proc not in ordered:
            ordered.append(proc)
    for proc in reversed(children):
        if proc is not None and proc not in ordered:
            ordered.append(proc)
    for proc in ordered:
        timeout=7.0 if proc is active_qq else 2.0
        stop_process(proc, timeout=timeout)

if __name__=='__main__':
    result=1
    try: result=main()
    except Exception as exc: print('WhaleTalk SnowLuma: '+str(exc),file=sys.stderr,flush=True)
    finally:
        shutdown_all()
    sys.exit(result)
