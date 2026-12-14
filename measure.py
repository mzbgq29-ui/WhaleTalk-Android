"""Offline comparison in the same ARM64 image. No Android UI, PRoot, account or model traffic."""
import http.client, json, os, platform, secrets, shutil, sqlite3, statistics, subprocess, time, traceback, zipfile
from pathlib import Path

assert platform.machine() == 'aarch64' and Path('/results').is_dir()
timer = time.monotonic
python = '/opt/astrbot-venv/bin/python'
manager = Path('/manager')
data = Path('/persistent/astrbot/data')
config = data / 'cmd_config.json'
record = manager / 'astrbot-startup.json'
preset = next(p for p in json.loads(Path('/candidate/catalog.json').read_text())['items'] if p['id'] == 'blue-whale')
target = '安卓预设·' + preset['name']
password_file = Path('/persistent/manager/astrbot-initial-password')
args = ['/manager/launch_astrbot.py', '--webui-dir', '/opt/astrbot/astrbot/dashboard/dist']

def write(path, obj):
    path.write_text(json.dumps(obj, ensure_ascii=False))

def prepare(arm):
    for root in (manager, Path('/persistent')):
        if root.exists(): shutil.rmtree(root)
    manager.mkdir()
    for name in Path('/' + arm).glob('*.py'):
        shutil.copyfile(name, manager/name.name)
    data.mkdir(parents=True)
    password_file.parent.mkdir(parents=True)
    password_file.write_text('Aa7' + secrets.token_hex(20))
    Path('/persistent/home').mkdir()
    with zipfile.ZipFile('/assets/bigfish/bundled-plugins.zip') as bundle:
        bundle.extractall(data)
    (data/'python').rename(data/'site-packages')
    for folder, name in (('observer','android_observer'),('workbench','whaletalk_workbench')):
        shutil.copytree('/assets/' + folder, data/'plugins'/('astrbot_plugin_' + name))
    write(config, dict(config_version=5, admins_id=[], platform=[], disable_metrics=True,
        dashboard=dict(host='127.0.0.1', port=6185),
        provider_sources=[dict(id='bigfish', provider='openai', type='openai_chat_completion',
            provider_type='chat_completion', enable=True, api_base='http://127.0.0.1:21815/v1', key=['offline-fixture'])],
        provider=[dict(id='bigfish-chat', provider_source_id='bigfish', model='offline-chat',
            type='openai_chat_completion', provider_type='chat_completion', enable=True)],
        agent_runner=dict(runner_type='local', config=dict(persona=dict(persona_id=target if arm=='candidate' else 'default'),
            model=dict(provider_id='bigfish-chat')))))

def confirm():
    with sqlite3.connect(data/'data_v4.db') as db:
        assert db.execute('SELECT system_prompt FROM personas WHERE persona_id=?',(target,)).fetchall() == [(preset['prompt'],)]
    assert json.loads(config.read_text(encoding='utf-8-sig'))['agent_runner']['config']['persona']['persona_id'] == target

def install_previous():
    with sqlite3.connect(data/'data_v4.db') as db:
        db.execute("""INSERT INTO personas (persona_id,system_prompt,created_at,updated_at,sort_order,begin_dialogs)
                    VALUES (?,?,datetime('now'),datetime('now'),0,'[]')""",(target,preset['prompt']))
    cfg=json.loads(config.read_text(encoding='utf-8-sig'))
    cfg['agent_runner']['config'].setdefault('persona', {})['persona_id'] = target
    write(config, cfg)

def ready():
    conn = http.client.HTTPConnection('127.0.0.1',6185,timeout=.5)
    try:
        conn.request('GET','/')
        response = conn.getresponse()
        return response.status == 200 and b'<html' in response.read(4096).lower()
    except (OSError, http.client.HTTPException): return False
    finally: conn.close()

def launch(arm, fresh=False):
    nonce = secrets.token_hex(16)
    env=dict(PATH='/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin', HOME='/persistent/home', USER='root',
             LANG='C.UTF-8', TERM='xterm-256color', TMPDIR='/tmp', ASTRBOT_ROOT='/persistent/astrbot',
             ASTRBOT_MANAGER_OWNED_SERVICE='1', ASTRBOT_MANAGER_OBSERVATION_NONCE=nonce)
    if arm=='candidate':
        env['PYTHONUNBUFFERED']='1'
        if fresh:
            env['WHALETALK_FIRST_PERSONA']=nonce
            write(manager/'initial-persona.json',dict(nonce=nonce,id=target,prompt=preset['prompt']))
    begin=timer()
    if arm=='baseline':
        check=subprocess.run([python,'/manager/astrbot_instance.py'],env=env,capture_output=True,check=True,timeout=40)
        assert json.loads(check.stdout)['status']=='free'
        command=['/bin/sh','-lc','cd /opt/astrbot && export ASTRBOT_DASHBOARD_INITIAL_PASSWORD="$(cat /persistent/manager/astrbot-initial-password)" && exec ' + ' '.join([python]+args)]
    else: command=[python]+args
    spawn=timer()
    with open('/tmp/engine-output','w') as output:
        proc=subprocess.Popen(command,env=env,stdout=output,stderr=subprocess.STDOUT)
        first=None
        due=spawn
        try:
            while timer()-begin < 90:
                if proc.poll() is not None: raise RuntimeError('Engine exited ' + str(proc.returncode))
                scheduled=timer()>=due
                if record.exists():
                    rec=json.loads(record.read_text())
                    if rec['nonce']==nonce:
                        if rec['migration'] in ('failed','unsupported'): raise RuntimeError('Migration ' + rec['migration'])
                        if rec['migration']=='passed' and rec['version']=='4.29.3' and (first is None or scheduled) and ready():
                            if first is None:
                                first=timer()
                                if arm=='candidate':
                                    # The third-party stage is loaded after the migration is recorded.
                                    assert 'astrbot.core.provider.entities' in rec['runtimePatches']['deferredImports'], rec['runtimePatches']
                                    assert rec['runtimePatches']['chatGuard']=='installed'
                            if scheduled:
                                seen=timer()
                                return dict(launch_ms=round((first-begin)*1000),policy_ms=round((seen-begin)*1000),
                                            preflight_ms=round((spawn-begin)*1000))
                now=timer()
                if scheduled:
                    due=now+(5 if arm=='baseline' else .25 if now-spawn<30 else .5 if now-spawn<90 else 1)
                time.sleep(.02)
            raise RuntimeError('Engine did not provide the dashboard and migration evidence within 90s')
        finally:
            if proc.poll() is None:
                proc.terminate()
                try: proc.wait(8)
                except subprocess.TimeoutExpired: proc.kill(); proc.wait()

def compare():
    results=[]
    for i in range(4):
        for arm in (['baseline','candidate'] if i%2==0 else ['candidate','baseline']):
            prepare(arm)
            first=launch(arm,True)
            if arm=='baseline':
                install_previous()
                restart=launch(arm)
                first={key:first[key]+restart[key] for key in first}
            confirm()
            warm=launch(arm)
            confirm()
            row=dict(arm=arm, trial=i+1, setup=first, regular=warm)
            print(row,flush=True)
            results.append(row)
            write(Path('/results/results.json'),results)
    lines=['## ARM64 Ubuntu, same APK runtime, 4 trials per arm, median milliseconds',
           'Actual launcher to first HTML and verified migration, then probe schedule replay. No QQ or model traffic.',
           'Setup sums two launches in v2.1.0, one here. Excludes stop and Android-side I/O. No extra 500ms manager wait charged.']
    for phase in ('setup','regular'):
        for arm in ('baseline','candidate'):
            stats={k:statistics.median(r[phase][k] for r in results if r['arm']==arm) for k in ('launch_ms','policy_ms','preflight_ms')}
            lines.append(f'{phase} {arm} {stats}')
    Path('/results/summary.txt').write_text('\n\n'.join(lines))

    # Force late imports in a separate process so this doesn't change the launch measurements.
    subprocess.run([python, '-B', '-c', '''
import sys, typing
sys.path[:0] = ['/opt/astrbot', '/candidate']
import runtime_bootstrap
runtime_bootstrap.initialize_runtime_bootstrap()
import mobile_imports
from astrbot import __version__
finder = mobile_imports.install(__version__)
from astrbot.core import core_lifecycle
from astrbot.core.provider import entities
from astrbot.core.pipeline.process_stage.method.agent_sub_stages import third_party
assert set(finder.applied)==set(mobile_imports._HASHES) and finder not in sys.meta_path, finder.applied
for package in ['google.genai', 'anthropic', 'dashscope']:
    assert package not in sys.modules, package
anno = typing.get_type_hints(entities.LLMResponse)['raw_completion']
assert typing.get_type_hints(entities.LLMResponse.__init__)['raw_completion']==anno
from google.genai.types import GenerateContentResponse
from anthropic.types import Message
assert entities.AnthropicMessage is Message and entities.GenerateContentResponse is GenerateContentResponse
assert {Message, GenerateContentResponse}.issubset(typing.get_args(anno))
from astrbot.core.agent.runners.dashscope.dashscope_agent_runner import DashscopeAgentRunner
assert third_party.DashscopeAgentRunner is DashscopeAgentRunner
print('Late imports and upstream annotation lookups passed')
'''], env=dict(HOME='/persistent/home', LANG='C.UTF-8', ASTRBOT_ROOT='/persistent/astrbot'), check=True, timeout=75)

try: compare()
except Exception:
    log=Path('/tmp/engine-output')
    errors=[line[:300] for line in log.read_text(errors='replace').splitlines() if any(t in line for t in ('Error:', 'Exception:', 'Traceback', 'Failed to initialize', 'CRITICAL'))] if log.exists() else []
    Path('/results/error.txt').write_text('\n'.join(errors[-20:])+'\n'+traceback.format_exc())
    raise
