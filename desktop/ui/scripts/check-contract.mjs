import fs from 'node:fs';
import assert from 'node:assert/strict';
import ts from 'typescript';
const root=new URL('../',import.meta.url),read=path=>fs.readFileSync(new URL(path,root),'utf8');
const source=(path)=>ts.createSourceFile(path,read(path),ts.ScriptTarget.Latest,true,path.endsWith('tsx')?ts.ScriptKind.TSX:ts.ScriptKind.TS);
const registered=[...read('../src-tauri/src/lib.rs').matchAll(/commands::(\w+),?\s*$/gm)].map(x=>x[1]).sort();
const types=source('src/api/types.ts');const map=types.statements.find(x=>ts.isInterfaceDeclaration(x)&&x.name.text==='CommandMap');
assert(map,'CommandMap must exist');const contracts=new Map(map.members.map(m=>[m.name.getText(types).replaceAll("'",''),m.type.elements[0]]));
assert.equal(registered.length,57,'Backend command count changed: review the contract');
assert.deepEqual([...contracts.keys()].sort(),registered,'Frontend DTO map must match all registered Rust commands');
const bridge=source('src/api/bridge.ts'),seen=new Set();
function visit(node){if(ts.isCallExpression(node)&&node.expression.getText(bridge)==='command'&&ts.isStringLiteral(node.arguments[0])){const name=node.arguments[0].text;assert(contracts.has(name),`Unknown bridge command ${name}`);seen.add(name);const args=contracts.get(name);if(ts.isTypeLiteralNode(args)){const expected=args.members.map(m=>m.name.getText(types)).sort();const actual=node.arguments[1];assert(actual&&ts.isObjectLiteralExpression(actual),`${name} needs an explicit IPC argument object`);assert.deepEqual(actual.properties.map(p=>p.name.getText(bridge)).sort(),expected,`${name}: camelCase IPC argument fields differ`);}}ts.forEachChild(node,visit);}visit(bridge);
assert.deepEqual([...seen].sort(),registered,'Every command needs a named bridge wrapper');
const cases=[...read('src/api/mock.ts').matchAll(/case '([^']+)':/g)].map(x=>x[1]);for(const name of registered)assert(cases.includes(name),`${name}: missing browser adapter`);
const uiFiles=fs.readdirSync(new URL('src/pages/',root)).filter(f=>f.endsWith('.tsx'));
for(const name of uiFiles){const code=read(`src/pages/${name}`);assert(!/disabled=\{isTauri\}/u.test(code),`${name}: native feature disabled`);assert(!/请在 AstrBot 管理后台完成|宿主尚未提供|当前宿主尚未/u.test(code),`${name}: obsolete placeholder`);}
assert(!read('src/App.tsx').includes('position: \'fixed\''),'Shell must not restore a bottom overlay dock');
console.log('PASS: 57 registered commands, exact IPC fields, 57 typed wrappers, 57 mock handlers, no native-disabled placeholders.');
