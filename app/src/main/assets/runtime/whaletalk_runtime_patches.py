"""Version-checked runtime stability & UX guards for pinned AstrBot / aiocqhttp.

Installed by launch_astrbot.py before AstrBot boots. Every guard checks exact
upstream versions / signatures and degrades safely without crashing startup.
"""
import asyncio
import contextvars
import functools
import importlib.metadata
import inspect
import json
import re
import sys

SUPPORTED_ASTRBOT_VERSIONS = ("4.29.1", "4.29.3")
DEFAULT_SEGMENTED_REPLY_REGEX = ".*?[。？！~…]+|.+$"

_OPEN_TO_CLOSE = {
    "“": "”",
    "‘": "’",
    "「": "」",
    "『": "』",
    "（": "）",
    "(": ")",
    "【": "】",
    "[": "]",
    "《": "》",
    "〈": "〉",
}
_CLOSE_CHARS = frozenset(_OPEN_TO_CLOSE.values())
_SENTENCE_END_CHARS = frozenset("。？！~～…!?")
_TRAILING_ATTACH_CHARS = frozenset("”’」』）)】]》〉。？！~～…!?*\"'")
_PURE_PUNCT_RE = re.compile(r'^[\s。？！?!~～….,，、;；:："\'“”‘’「」『』（）()【】\[\]《》〈〉*`\-—]+$')
_URL_RE = re.compile(r"https?://[^\s<>()「」『』（）【】《》“”]+")
_REMINDER_USER_RE = re.compile(
    r"User ID:\s*([^\s,\n<>]+)\s*,\s*Nickname:\s*([^<\n]+?)(?=\s*(?:</system_reminder>|\n|$))"
)
_GROUP_SPEAKER_RE = re.compile(
    r"群聊发言人[：:]\s*([^\n（(]+?)\s*[（(]QQ[:：]?\s*([0-9A-Za-z_-]+)[）)]"
)


def _find_protected_spans(text: str) -> list[tuple[int, int]]:
    """Return non-overlapping [start, end) spans that must not be split inside."""
    spans: list[tuple[int, int]] = []
    # Fenced code blocks ```...```
    i = 0
    n = len(text)
    while i < n:
        if text.startswith("```", i):
            end = text.find("```", i + 3)
            if end != -1:
                spans.append((i, end + 3))
                i = end + 3
                continue
        if text[i] == "`":
            end = text.find("`", i + 1)
            if end != -1 and "\n" not in text[i:end]:
                spans.append((i, end + 1))
                i = end + 1
                continue
        i += 1

    # URLs (skip if already inside code span)
    for match in _URL_RE.finditer(text):
        s, e = match.span()
        if not any(ps <= s and e <= pe for ps, pe in spans):
            spans.append((s, e))

    spans.sort()
    return spans


def _compute_paired_positions(text: str, protected: list[tuple[int, int]]) -> dict[int, int]:
    """Match paired quotes/brackets/markdown asterisks only when cleanly closed."""
    def in_protected(pos: int) -> bool:
        for s, e in protected:
            if s <= pos < e:
                return True
            if s > pos:
                break
        return False

    pairs: dict[int, int] = {}
    stacks: dict[str, list[int]] = {}
    sym_open: dict[str, int | None] = {'"': None, "*": None}

    i = 0
    n = len(text)
    while i < n:
        if in_protected(i):
            i += 1
            continue
        ch = text[i]
        if ch in _OPEN_TO_CLOSE:
            stacks.setdefault(ch, []).append(i)
        elif ch in _CLOSE_CHARS:
            for opener, closer in _OPEN_TO_CLOSE.items():
                if closer == ch and stacks.get(opener):
                    start = stacks[opener].pop()
                    pairs[start] = i
                    break
        elif ch == '"':
            if sym_open['"'] is None:
                sym_open['"'] = i
            else:
                start = sym_open['"']
                if "\n\n" not in text[start:i]:
                    pairs[start] = i
                sym_open['"'] = None
        elif ch == "*":
            # Treat **...** as a single paired marker, *...* as action/emphasis
            if i + 1 < n and text[i + 1] == "*":
                end = text.find("**", i + 2)
                if end != -1 and "\n" not in text[i:end] and end > i + 2:
                    pairs[i] = end + 1
                    i = end + 2
                    continue
            if sym_open["*"] is None:
                # Only treat '*' as an opener if a closing '*' exists on the same line
                nxt = text.find("*", i + 1)
                if nxt != -1 and "\n" not in text[i:nxt] and nxt > i + 1:
                    sym_open["*"] = i
            else:
                start = sym_open["*"]
                if "\n" not in text[start:i] and i > start + 1:
                    pairs[start] = i
                sym_open["*"] = None
        elif ch == "\n":
            # Reset unmatched single-line '*' opener on newline
            sym_open["*"] = None
        i += 1

    return pairs


def split_segmented_reply_text(text: str) -> list[str]:
    """Split a reply into natural chat bubbles without mangling paired punctuation."""
    if not text or not text.strip():
        return []

    protected = _find_protected_spans(text)
    pairs = _compute_paired_positions(text, protected)
    close_to_open = {end: start for start, end in pairs.items()}

    def protected_end_at(pos: int) -> int | None:
        for s, e in protected:
            if s == pos:
                return e
            if s > pos:
                break
        return None

    def is_ellipsis_dot(pos: int) -> bool:
        if text[pos] != ".":
            return False
        # Require at least 3 consecutive dots: ...
        left = pos
        while left > 0 and text[left - 1] == ".":
            left -= 1
        right = pos
        while right + 1 < len(text) and text[right + 1] == ".":
            right += 1
        return (right - left + 1) >= 3

    def is_terminator_at(pos: int) -> bool:
        ch = text[pos]
        if ch in _SENTENCE_END_CHARS:
            return True
        if ch == "." and is_ellipsis_dot(pos):
            return True
        return False

    segments: list[str] = []
    seg_start = 0
    active_closers: list[int] = []
    n = len(text)
    i = 0

    def emit_up_to(end_idx: int) -> None:
        nonlocal seg_start
        chunk = text[seg_start:end_idx].strip()
        seg_start = end_idx
        if not chunk:
            return
        if segments and _PURE_PUNCT_RE.match(chunk):
            segments[-1] = segments[-1] + chunk
        else:
            segments.append(chunk)

    while i < n:
        prot_end = protected_end_at(i)
        if prot_end is not None:
            i = prot_end
            # Split cleanly right after a fenced code block if followed by newline/text
            if not active_closers and text[prot_end - 3:prot_end] == "```":
                emit_up_to(i)
            continue

        ch = text[i]

        # Track paired delimiters
        if i in pairs:
            active_closers.append(pairs[i])
            i += 1
            continue

        if i in active_closers:
            active_closers.remove(i)
            # Check if the closed span ended with sentence-ending punctuation
            # e.g. “别担心！” or （叹气。） or *抬头看你。*
            inner_prev = i - 1
            while inner_prev >= seg_start and text[inner_prev] in ("*", '"', "'", "”", "’", "」", "』", "）", ")", "】", "]", "》", "〉"):
                inner_prev -= 1
            ended_sentence = inner_prev >= seg_start and is_terminator_at(inner_prev)
            i += 1
            if not active_closers and ended_sentence:
                # Absorb any consecutive trailing punctuation or immediately closing markers
                while i < n and text[i] in _TRAILING_ATTACH_CHARS and i not in pairs:
                    if i in close_to_open:
                        break
                    if text[i] == "." and not is_ellipsis_dot(i):
                        break
                    i += 1
                emit_up_to(i)
            continue

        if not active_closers:
            if ch == "\n":
                emit_up_to(i)
                while i < n and text[i] in ("\r", "\n"):
                    i += 1
                seg_start = i
                continue

            if is_terminator_at(i):
                # Consume full run of sentence-ending punctuation (e.g., ！？, ……, ~~~, ...)
                while i < n and (text[i] in _SENTENCE_END_CHARS or (text[i] == "." and is_ellipsis_dot(i))):
                    i += 1
                # Consume any stray unmatched closing punctuation right after the terminator
                while i < n and text[i] in _TRAILING_ATTACH_CHARS and i not in pairs:
                    if text[i] == "." and not is_ellipsis_dot(i):
                        break
                    i += 1
                emit_up_to(i)
                continue

        i += 1

    if seg_start < n:
        emit_up_to(n)

    return segments if segments else [text.strip()]


def _should_use_smart_segmentation(split_mode: str, regex: str | None) -> bool:
    if (split_mode or "regex") != "regex":
        return False
    normalized = (regex or "").strip()
    return normalized in ("", DEFAULT_SEGMENTED_REPLY_REGEX)


def install_aiocqhttp_ws_guard() -> str:
    """Prevent stale reverse-WS exit from deleting a newer same-account API socket."""
    try:
        version = importlib.metadata.version("aiocqhttp")
    except importlib.metadata.PackageNotFoundError:
        return "missing"
    if version != "1.4.4":
        return "unsupported"

    import aiocqhttp

    cls = getattr(aiocqhttp, "CQHttp", None)
    original = getattr(cls, "_remove_wsr_api_client", None) if cls is not None else None
    if not callable(original):
        return "unsupported"
    if getattr(original, "_whaletalk_ws_guard", False):
        return "installed"

    websocket_proxy = getattr(aiocqhttp, "websocket", None)
    if websocket_proxy is None:
        return "unsupported"

    @functools.wraps(original)
    def safe_remove_wsr_api_client(self) -> None:
        try:
            ws = websocket_proxy._get_current_object()
            self_id = websocket_proxy.headers["X-Self-ID"]
        except Exception:
            return original(self)
        clients = getattr(self, "_wsr_api_clients", None)
        if isinstance(clients, dict) and clients.get(self_id) is ws:
            del clients[self_id]

    safe_remove_wsr_api_client._whaletalk_ws_guard = True
    cls._remove_wsr_api_client = safe_remove_wsr_api_client
    return "installed"


def install_segmented_reply_guard(astrbot_version: str) -> str:
    """Install punctuation-safe segmented reply for default regex & aiocqhttp streaming."""
    if astrbot_version not in SUPPORTED_ASTRBOT_VERSIONS:
        return "unsupported"

    from astrbot.core.pipeline.result_decorate.stage import ResultDecorateStage

    orig_init = getattr(ResultDecorateStage, "initialize", None)
    orig_split = getattr(ResultDecorateStage, "_split_text_by_words", None)
    if not callable(orig_init) or not callable(orig_split):
        return "unsupported"

    if not getattr(orig_init, "_whaletalk_seg_guard", False):
        @functools.wraps(orig_init)
        async def wrapped_initialize(self, ctx):
            await orig_init(self, ctx)
            use_smart = _should_use_smart_segmentation(
                getattr(self, "split_mode", "regex"),
                getattr(self, "regex", ""),
            )
            self._whaletalk_smart_seg = use_smart
            if use_smart:
                # Route through _split_text_by_words so the rest of ResultDecorateStage.process
                # (thresholds, cleanup rules, TTS, quote/mention, hooks) stays 100% intact.
                self.split_mode = "words"

        @functools.wraps(orig_split)
        def wrapped_split_text_by_words(self, text: str) -> list[str]:
            if getattr(self, "_whaletalk_smart_seg", False):
                return split_segmented_reply_text(text)
            return orig_split(self, text)

        wrapped_initialize._whaletalk_seg_guard = True
        wrapped_split_text_by_words._whaletalk_seg_guard = True
        ResultDecorateStage.initialize = wrapped_initialize
        ResultDecorateStage._split_text_by_words = wrapped_split_text_by_words

    # Also protect aiocqhttp streaming fallback against slicing closing quotes/brackets.
    try:
        from astrbot.core.message.components import Plain
        from astrbot.core.message.message_event_result import MessageChain
        from astrbot.core.platform.sources.aiocqhttp.aiocqhttp_message_event import (
            AiocqhttpMessageEvent,
        )

        orig_streaming = getattr(AiocqhttpMessageEvent, "send_streaming", None)
        if callable(orig_streaming) and not getattr(orig_streaming, "_whaletalk_seg_guard", False):
            @functools.wraps(orig_streaming)
            async def safe_send_streaming(self, generator, use_fallback: bool = False):
                if not use_fallback:
                    return await orig_streaming(self, generator, use_fallback=False)

                buffer = ""
                async for chain in generator:
                    if isinstance(chain, MessageChain):
                        for comp in chain.chain:
                            if isinstance(comp, Plain):
                                buffer += comp.text
                                parts = split_segmented_reply_text(buffer)
                                # Flush all segments except the last, which may still receive
                                # trailing punctuation or closing quotes in the next chunk.
                                if len(parts) > 1:
                                    for ready in parts[:-1]:
                                        await self.send(MessageChain([Plain(ready)]))
                                        await asyncio.sleep(1.5)
                                    buffer = parts[-1]
                            else:
                                if buffer.strip():
                                    for ready in split_segmented_reply_text(buffer):
                                        await self.send(MessageChain([Plain(ready)]))
                                        await asyncio.sleep(1.5)
                                    buffer = ""
                                await self.send(MessageChain(chain=[comp]))
                                await asyncio.sleep(1.5)

                for tail in split_segmented_reply_text(buffer):
                    await self.send(MessageChain([Plain(tail)]))
                # Complete base event lifecycle (stats / hooks) with an empty generator.
                async def _empty():
                    if False:
                        yield None
                return await super(AiocqhttpMessageEvent, self).send_streaming(_empty(), use_fallback)

            safe_send_streaming._whaletalk_seg_guard = True
            AiocqhttpMessageEvent.send_streaming = safe_send_streaming
    except Exception:
        pass

    return "installed"


def extract_sender_from_content(content) -> tuple[str | None, str | None]:
    """Extract (user_id, nickname) embedded in AstrBot system_reminder text blocks."""
    texts: list[str] = []
    if isinstance(content, str):
        texts.append(content)
    elif isinstance(content, list):
        for item in content:
            if isinstance(item, dict) and isinstance(item.get("text"), str):
                texts.append(item["text"])
            elif isinstance(item, str):
                texts.append(item)
    if not texts:
        return None, None
    joined = "\n".join(texts)
    m = _REMINDER_USER_RE.search(joined)
    if m:
        uid = m.group(1).strip()
        nick = m.group(2).strip()
        if uid and nick and nick != "N/A":
            return uid, nick
        if uid:
            return uid, None
    m2 = _GROUP_SPEAKER_RE.search(joined)
    if m2:
        nick = m2.group(1).strip()
        uid = m2.group(2).strip()
        if uid:
            return uid, nick or None
    return None, None


def _resolve_event_sender(event) -> tuple[str, str]:
    msg_obj = getattr(event, "message_obj", None)
    sender = getattr(msg_obj, "sender", None)
    uid = str(getattr(sender, "user_id", "") or "").strip()
    if not uid and callable(getattr(event, "get_sender_id", None)):
        try:
            uid = str(event.get_sender_id() or "").strip()
        except Exception:
            uid = ""
    nick = str(getattr(sender, "nickname", "") or "").strip()
    if not nick or nick == "N/A":
        raw = getattr(msg_obj, "raw_message", None)
        if isinstance(raw, dict) and isinstance(raw.get("sender"), dict):
            raw_sender = raw["sender"]
            nick = str(raw_sender.get("card") or raw_sender.get("nickname") or "").strip()
    if (not nick or nick == "N/A") and callable(getattr(event, "get_sender_name", None)):
        try:
            nick = str(event.get_sender_name() or "").strip()
        except Exception:
            nick = ""
    if not nick or nick == "N/A":
        nick = uid or "群友"
    return uid, nick


def _patch_group_chat_plus_module(module) -> None:
    """Attach sender metadata when group_chat_plus saves/refreshes official history."""
    if module is None:
        return

    cm_cls = getattr(module, "ContextManager", None)
    if cm_cls is not None:
        orig_save = getattr(cm_cls, "save_to_official_conversation", None)
        if callable(orig_save) and not getattr(orig_save, "_whaletalk_sender_guard", False):
            @staticmethod
            @functools.wraps(orig_save)
            async def patched_save(event, user_message: str, bot_message: str, context):
                return await _run_with_sender_enriched_history(
                    orig_save,
                    context,
                    event,
                    cached_messages=None,
                    user_message=user_message,
                    args=(event, user_message, bot_message, context),
                    kwargs={},
                )

            patched_save._whaletalk_sender_guard = True
            cm_cls.save_to_official_conversation = patched_save

        orig_save_cache = getattr(cm_cls, "save_to_official_conversation_with_cache", None)
        if callable(orig_save_cache) and not getattr(orig_save_cache, "_whaletalk_sender_guard", False):
            @staticmethod
            @functools.wraps(orig_save_cache)
            async def patched_save_with_cache(
                event, cached_messages, user_message: str, bot_message: str, context, save_kind: str = "normal"
            ):
                return await _run_with_sender_enriched_history(
                    orig_save_cache,
                    context,
                    event,
                    cached_messages=cached_messages,
                    user_message=user_message,
                    args=(event, cached_messages, user_message, bot_message, context, save_kind),
                    kwargs={},
                )

            patched_save_with_cache._whaletalk_sender_guard = True
            cm_cls.save_to_official_conversation_with_cache = patched_save_with_cache

    # Patch main plugin refresh path so official history without top-level sender recovers it
    # from embedded <system_reminder> blocks instead of collapsing everyone to "群友".
    for obj in vars(module).values():
        if not inspect.isclass(obj):
            continue
        orig_refresh = getattr(obj, "_refresh_history_after_wait", None)
        if callable(orig_refresh) and not getattr(orig_refresh, "_whaletalk_sender_guard", False):
            @functools.wraps(orig_refresh)
            async def patched_refresh(self, event, chat_id, current_history, max_context, *args, **kwargs):
                ctx = getattr(self, "context", None)
                cm = getattr(ctx, "conversation_manager", None) if ctx is not None else None
                if cm is not None:
                    _ensure_cm_get_wrapped(cm)
                return await orig_refresh(self, event, chat_id, current_history, max_context, *args, **kwargs)

            patched_refresh._whaletalk_sender_guard = True
            obj._refresh_history_after_wait = patched_refresh


def _backfill_message_list_senders(messages: list) -> bool:
    changed = False
    for msg in messages:
        if not isinstance(msg, dict) or msg.get("role") != "user":
            continue
        sender = msg.get("sender")
        if isinstance(sender, dict) and (sender.get("user_id") or sender.get("id")) and (sender.get("nickname") or sender.get("name")):
            continue
        uid, nick = extract_sender_from_content(msg.get("content"))
        if uid or nick:
            msg["sender"] = {
                "user_id": uid or "",
                "nickname": nick or uid or "群友",
            }
            changed = True
    return changed


def _backfill_conversation_senders(conv) -> None:
    if conv is None:
        return
    # AstrBot 4.29.3 Conversation stores JSON-serialized messages in `conv.history: str`.
    raw_history = getattr(conv, "history", None)
    if isinstance(raw_history, str) and raw_history.strip():
        try:
            parsed = json.loads(raw_history)
        except Exception:
            parsed = None
        if isinstance(parsed, list) and _backfill_message_list_senders(parsed):
            conv.history = json.dumps(parsed, ensure_ascii=False)
    elif isinstance(raw_history, list):
        _backfill_message_list_senders(raw_history)

    # Also support ConversationV2-like objects whose messages live in `conv.content: list`.
    content = getattr(conv, "content", None)
    if isinstance(content, list):
        _backfill_message_list_senders(content)


def _enrich_history_list_with_senders(history, event, cached_messages, user_message: str = "") -> None:
    if not isinstance(history, list):
        return
    # Build lookup queue from cached_messages by content text
    cached_by_text: dict[str, list[dict[str, str]]] = {}
    if isinstance(cached_messages, list):
        for item in cached_messages:
            if not isinstance(item, dict) or item.get("role") != "user":
                continue
            text = item.get("content")
            uid = str(item.get("sender_id") or item.get("user_id") or "").strip()
            nick = str(item.get("sender_name") or item.get("nickname") or "").strip()
            if isinstance(text, str) and (uid or nick):
                cached_by_text.setdefault(text, []).append(
                    {"user_id": uid, "nickname": nick or uid or "群友"}
                )

    ev_uid, ev_nick = _resolve_event_sender(event)
    ev_sender = {"user_id": ev_uid, "nickname": ev_nick} if (ev_uid or ev_nick) else None
    has_current_user_message = isinstance(user_message, str) and bool(user_message.strip())

    # Enrich any user entries lacking sender metadata (preserve already tagged entries)
    untagged_user_indices: list[int] = []
    for idx, msg in enumerate(history):
        if not isinstance(msg, dict) or msg.get("role") != "user":
            continue
        sender = msg.get("sender")
        if isinstance(sender, dict) and (sender.get("user_id") or sender.get("nickname")):
            continue
        untagged_user_indices.append(idx)

    for pos_in_untagged, idx in enumerate(untagged_user_indices):
        msg = history[idx]
        content = msg.get("content")
        text_key = None
        if isinstance(content, str):
            text_key = content
        elif isinstance(content, list):
            for block in content:
                if isinstance(block, dict) and block.get("type") == "text" and isinstance(block.get("text"), str):
                    text_key = block["text"]
                    break
        if text_key and cached_by_text.get(text_key):
            msg["sender"] = cached_by_text[text_key].pop(0)
            continue
        uid, nick = extract_sender_from_content(content)
        if uid or nick:
            msg["sender"] = {"user_id": uid or "", "nickname": nick or uid or "群友"}
            continue
        # Only attribute the final newly-appended user entry when this save actually appended a user message
        if has_current_user_message and ev_sender is not None and pos_in_untagged == len(untagged_user_indices) - 1:
            if not text_key or text_key.strip() == user_message.strip() or text_key.strip() in user_message.strip():
                msg["sender"] = dict(ev_sender)


_ACTIVE_SAVE_CONTEXT: contextvars.ContextVar[tuple | None] = contextvars.ContextVar(
    "whaletalk_active_save_context", default=None
)


def _ensure_cm_update_wrapped(cm) -> None:
    orig_update = getattr(cm, "update_conversation", None)
    if not callable(orig_update) or getattr(orig_update, "_whaletalk_sender_ctx_guard", False):
        return

    @functools.wraps(orig_update)
    async def wrapped_update(*u_args, **u_kwargs):
        active = _ACTIVE_SAVE_CONTEXT.get()
        if active is not None:
            event, cached_messages, user_message = active
            history = u_kwargs.get("history")
            if history is None and len(u_args) >= 3:
                history = u_args[2]
            _enrich_history_list_with_senders(history, event, cached_messages, user_message)
        return await orig_update(*u_args, **u_kwargs)

    wrapped_update._whaletalk_sender_ctx_guard = True
    cm.update_conversation = wrapped_update


def _ensure_cm_get_wrapped(cm) -> None:
    orig_get = getattr(cm, "get_conversation", None)
    if not callable(orig_get) or getattr(orig_get, "_whaletalk_sender_backfill_guard", False):
        return

    @functools.wraps(orig_get)
    async def wrapped_get(*g_args, **g_kwargs):
        conv = await orig_get(*g_args, **g_kwargs)
        _backfill_conversation_senders(conv)
        return conv

    wrapped_get._whaletalk_sender_backfill_guard = True
    cm.get_conversation = wrapped_get


async def _run_with_sender_enriched_history(fn, context, event, cached_messages, user_message, args, kwargs):
    cm = getattr(context, "conversation_manager", None)
    if cm is None:
        return await fn(*args, **kwargs)
    _ensure_cm_update_wrapped(cm)
    token = _ACTIVE_SAVE_CONTEXT.set((event, cached_messages, user_message))
    try:
        return await fn(*args, **kwargs)
    finally:
        _ACTIVE_SAVE_CONTEXT.reset(token)


class _GroupChatPlusImportHook:
    """Post-import observer that patches astrbot_plugin_group_chat_plus once loaded."""

    def find_spec(self, fullname, path=None, target=None):
        return None

    @staticmethod
    def patch_loaded_modules() -> None:
        for name, mod in list(sys.modules.items()):
            if "astrbot_plugin_group_chat_plus" in name and mod is not None:
                _patch_group_chat_plus_module(mod)


def install_group_identity_guard(astrbot_version: str) -> str:
    """Strengthen group-chat speaker identification in AstrBot & group_chat_plus."""
    if astrbot_version not in SUPPORTED_ASTRBOT_VERSIONS:
        return "unsupported"

    from astrbot.core import astr_main_agent
    from astrbot.core.agent.message import TextPart

    orig_reminders = getattr(astr_main_agent, "_append_system_reminders", None)
    if not callable(orig_reminders):
        return "unsupported"

    if not getattr(orig_reminders, "_whaletalk_group_id_guard", False):
        @functools.wraps(orig_reminders)
        def enhanced_system_reminders(event, req, cfg, timezone):
            before_count = len(getattr(req, "extra_user_content_parts", []) or [])
            orig_reminders(event, req, cfg, timezone)
            if not cfg.get("identifier"):
                return
            msg_obj = getattr(event, "message_obj", None)
            group_id = getattr(msg_obj, "group_id", None)
            if not group_id:
                return
            uid, nick = _resolve_event_sender(event)
            if not uid and not nick:
                return
            note = (
                f"群聊发言人：{nick}（QQ: {uid}）。"
                "当前为多人共享群聊，请严格按每位成员的昵称/QQ 区分身份与上下文，不要把不同群成员混作同一个人。"
            )
            parts = getattr(req, "extra_user_content_parts", None)
            if isinstance(parts, list) and len(parts) > before_count:
                last = parts[-1]
                text = getattr(last, "text", None)
                if isinstance(text, str) and text.startswith("<system_reminder>") and text.endswith("</system_reminder>"):
                    inner = text[len("<system_reminder>"):-len("</system_reminder>")]
                    if "群聊发言人：" not in inner:
                        parts[-1] = TextPart(text=f"<system_reminder>{inner}\n{note}</system_reminder>")
                    return
            if isinstance(parts, list):
                parts.append(TextPart(text=f"<system_reminder>{note}</system_reminder>"))

        enhanced_system_reminders._whaletalk_group_id_guard = True
        astr_main_agent._append_system_reminders = enhanced_system_reminders

    # Patch group_chat_plus if already loaded, and hook plugin loading for future imports.
    _GroupChatPlusImportHook.patch_loaded_modules()
    try:
        from astrbot.core.star.star_manager import PluginManager

        for method_name in ("load", "reload", "reload_failed_plugin"):
            orig_method = getattr(PluginManager, method_name, None)
            if callable(orig_method) and not getattr(orig_method, "_whaletalk_gcp_hook", False):
                def _make_wrapper(target_fn):
                    @functools.wraps(target_fn)
                    async def wrapped(self, *args, **kwargs):
                        result = await target_fn(self, *args, **kwargs)
                        _GroupChatPlusImportHook.patch_loaded_modules()
                        return result

                    wrapped._whaletalk_gcp_hook = True
                    return wrapped

                setattr(PluginManager, method_name, _make_wrapper(orig_method))
    except Exception:
        pass

    return "installed"


def install(astrbot_version: str) -> dict[str, str]:
    """Install all WhaleTalk runtime patches and return per-guard status."""
    status = {}
    for key, fn in (
        ("aiocqhttpWsGuard", install_aiocqhttp_ws_guard),
        ("segmentedReplyGuard", lambda: install_segmented_reply_guard(astrbot_version)),
        ("groupIdentityGuard", lambda: install_group_identity_guard(astrbot_version)),
    ):
        try:
            status[key] = fn()
        except Exception:
            status[key] = "error"
    if astrbot_version == "4.29.3":
        # Never let a private management command fall through to the LLM on install failure.
        from whaletalk_chat import install as install_chat
        status["chatGuard"] = install_chat(astrbot_version)
    return status
