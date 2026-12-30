"""Deterministic synthetic replay. Uses only ephemeral history and repositories."""
import json, math, os, shutil, subprocess, sys, tempfile, time
from pathlib import Path

binary = Path(sys.argv[1]).resolve()
fixtures = Path(__file__).resolve().parents[1] / 'fixtures'
history = []
scores = {'cold': [], 'warm': [], 'decline': []}
timings = {'cold': [], 'cached': [], 'record': []}

def run(folder, *args, metric=None):
    start = time.perf_counter()
    result = subprocess.check_output([binary,*args], cwd=folder, env=env, text=True)
    if metric:
        timings[metric].append((time.perf_counter()-start)*1000)
    return result

def record(folder, command):
    run(folder,'record','--command',command,'--exit-code','0',metric='record')
    history.append(command)

def case(folder, prefix, expected, group):
    result = json.loads(run(folder,'suggest','--json','--prefix',prefix,
                            metric='cold' if group=='cold' else None))
    commands = [s['command'] for s in result]
    assert len(commands)<=3 and all(c.startswith(prefix) for c in commands)
    baseline = list(dict.fromkeys(c for c in reversed(history) if c.startswith(prefix)))[:3]
    scores[group].append((expected in commands, expected in baseline) if expected else
                         (not commands, not baseline))

def git(folder,*args):
    subprocess.run(['git',*args],cwd=folder,env=env,check=True,stdout=subprocess.DEVNULL)

with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    env = dict(os.environ, CMDLOOM_HOME=str(root/'state'), CMDLOOM_SESSION='replay',
               GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM='1',
               PATH=f"{root}:{os.environ['PATH']}")
    for tool in ('pnpm','npm','docker','make'):
        (root/tool).symlink_to('/bin/sh')  # availability only, never run
    for i in range(10):
        pnpm = shutil.copytree(fixtures/'pnpm-app', root/f'frontend-{i}')
        npm = shutil.copytree(fixtures/'npm-app', root/f'service-{i}')
        infra = root/f'ops-{i}'
        infra.mkdir()
        (infra/'compose.yaml').write_text('services: {}')
        (infra/'Makefile').write_text(f'check-{i}:\n\t@echo ok\n')
        repo = root/f'git-{i}'
        repo.mkdir()
        git(repo,'init','-q')
        (repo/'file').write_text('one')
        git(repo,'add','file')
        git(repo,'-c','user.name=Test','-c','user.email=test@example.invalid','commit','-qm','initial')
        (repo/'file').write_text('two')
        case(pnpm,['','p','pnpm d'][i%3],'pnpm dev','cold')
        case(npm,['n','','npm t'][i%3],'npm test','cold')
        case(infra,'do','docker compose ps','cold')
        case(repo,'git d','git diff','cold')
        record(pnpm,'pnpm dev')
        case(pnpm,'pnpm b','pnpm build','warm')
        record(npm,'npm test')
        case(npm,'npm','npm test','warm')
        record(infra,'docker compose ps')
        case(infra,'m',f'make check-{i}','warm')
        git(repo,'add','file')
        record(repo,'git add file')
        case(repo,'git','git diff --cached','warm')
        record(repo,'git diff --cached')
        case(pnpm,'pn','pnpm dev','warm')
        case(npm,'npm r','npm run build','warm')
        case(npm,'pnpm',None,'decline')
        case(infra,'sudo',None,'decline')
    for _ in range(60):
        run(repo,'suggest','--json',metric='cached')
    for group,rows in scores.items():
        print(group,len(rows),'cases, contextual and most-recent top 3:',
              *(f'{sum(v)/len(rows):.1%}' for v in zip(*rows)))
    valid = scores['cold']+scores['warm']
    hit,base = [sum(v)/len(valid) for v in zip(*valid)]
    print(f'overall {hit:.1%} vs {base:.1%}')
    for label,vals in timings.items():
        print(label,'p95',round(sorted(vals)[math.ceil(len(vals)*.95)-1],2),'ms')
    assert hit>=.75 and hit-base>=.10 and all(row[0] for row in scores['decline'])
