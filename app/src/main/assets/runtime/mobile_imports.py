# SPDX-License-Identifier: MIT
"""Avoid loading unused SDKs during the Android launch of the pinned AstrBot engine.

Only two known sources qualify. Never modify the guest tree or cache a variant
as an upstream .pyc. A different build or user edit gets the original loader.
"""
import hashlib
from importlib.machinery import PathFinder, SourceFileLoader
from pathlib import Path
import sys

_ENTITIES = 'astrbot.core.provider.entities'
_RUNNERS = 'astrbot.core.pipeline.process_stage.method.agent_sub_stages.third_party'
_HASHES = {
    _ENTITIES: '1d2f1c416f8e5ffd847a2e5424641ddfa2dc6dacdda02453434dc0e3f57b68b3',
    _RUNNERS: 'f974ace23679813cb6c770d5b2a4a697be9ef67f4e485156414d4594d584564f',
}

# Preserve explicit imports, star imports and runtime type-hint resolution.
_LAZY_EXPORTS = '''
import sys as _sys
_sdk = _sys.modules[__name__]

def __getattr__(name):
    if name not in _deferred:
        raise AttributeError(name)
    from importlib import import_module
    package, attr = _deferred[name]
    value = getattr(import_module(package), attr)
    globals()[name] = value
    return value

def __dir__():
    return sorted(set(globals()).union(_deferred))

__all__ = [name for name in __dir__() if not name.startswith('_')]
'''


def _adapt(name, source):
    if name == _ENTITIES:
        # Both references are postponed annotations. A provider still imports its own SDK.
        exports = {'AnthropicMessage': ('anthropic.types', 'Message'),
                   'GenerateContentResponse': ('google.genai.types', 'GenerateContentResponse')}
        source = source.replace('from anthropic.types import Message as AnthropicMessage', '')
        source = source.replace('from google.genai.types import GenerateContentResponse', '')
        for alias in exports:
            source = source.replace('| ' + alias, '| _sdk.' + alias)
    else:
        path = 'astrbot.core.agent.runners.dashscope.dashscope_agent_runner'
        exports = {'DashscopeAgentRunner': (path, 'DashscopeAgentRunner')}
        source = source.replace(f'from {path} import (\n    DashscopeAgentRunner,\n)', '')
        source = source.replace('runner = DashscopeAgentRunner[', 'runner = _sdk.DashscopeAgentRunner[')
    return source + '\n_deferred = ' + repr(exports) + '\n' + _LAZY_EXPORTS


class _InMemoryLoader(SourceFileLoader):
    def __init__(self, name, path, source):
        super().__init__(name, path)
        self.source = source

    def get_code(self, fullname):
        return self.source_to_code(self.source, self.path)


class _MobileImports:
    def __init__(self, root):
        self.root = root
        self.remaining = set(_HASHES)
        self.applied = []

    def find_spec(self, fullname, path=None, target=None):
        if fullname not in self.remaining:
            return None
        spec = PathFinder.find_spec(fullname, path, target)
        # If there is no path spec, allow the rest of the import chain to run untouched.
        if spec is None:
            return None
        self.remaining.remove(fullname)
        if not self.remaining:
            sys.meta_path.remove(self)
        expected = self.root.joinpath(*fullname.split('.')).with_suffix('.py')
        if spec.origin != str(expected) or type(spec.loader) is not SourceFileLoader:
            return spec
        try:
            if expected.is_symlink() or expected.stat().st_size > 32 * 1024:
                return spec
            data = expected.read_bytes()
        except OSError:
            return spec
        if hashlib.sha256(data).hexdigest() != _HASHES[fullname]:
            return spec
        spec.loader = _InMemoryLoader(fullname, spec.origin, _adapt(fullname, data.decode('utf-8')))
        self.applied.append(fullname)
        return spec


def install(version, root=Path('/opt/astrbot')):
    if version != '4.29.3' or PathFinder not in sys.meta_path or any(name in sys.modules for name in _HASHES):
        return None
    finder = _MobileImports(root)
    sys.meta_path.insert(sys.meta_path.index(PathFinder), finder)
    return finder
