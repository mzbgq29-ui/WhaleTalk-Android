"""Install the bundled first-run persona once, after migration and before PersonaManager loads."""
import json
from pathlib import Path


async def install(db, config_manager, nonce, path=Path("/manager/initial-persona.json")):
    if not path.is_file() or path.is_symlink() or path.stat().st_size > 128 * 1024:
        raise ValueError("Invalid first-run persona record")
    request = json.loads(path.read_text(encoding="utf-8"))
    if request.get("nonce") != nonce:
        raise ValueError("First-run persona does not belong to this launch")
    target, prompt = request["id"], request["prompt"]
    runner = config_manager.default_conf["agent_runner"]
    if (runner["runner_type"] != "local" or runner["config"]["persona"]["persona_id"] != target
            or not target.startswith("安卓预设·") or not 0 < len(prompt) <= 12000):
        raise ValueError("Unexpected first-run persona configuration")
    if await db.get_persona_by_id(target) is None:
        await db.insert_persona(persona_id=target, system_prompt=prompt)
