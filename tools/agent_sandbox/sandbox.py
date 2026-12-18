#!/usr/bin/env python3
"""Compatibility shim for the split sandbox modules.

The implementation now lives in the sibling modules (config, memory_store,
llm_client, tool_defs, mock_executor, agent, cli). This file keeps the
historical entry point `python tools/agent_sandbox/sandbox.py` working.
"""

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

from tools.agent_sandbox.config import *  # noqa: F401,F403
from tools.agent_sandbox.memory_store import *  # noqa: F401,F403
from tools.agent_sandbox.llm_client import *  # noqa: F401,F403
from tools.agent_sandbox.tool_defs import *  # noqa: F401,F403
from tools.agent_sandbox.mock_executor import *  # noqa: F401,F403
from tools.agent_sandbox.agent import *  # noqa: F401,F403
from tools.agent_sandbox.cli import *  # noqa: F401,F403


if __name__ == "__main__":
    main()