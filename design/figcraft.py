"""Small client for FigCraft's MCP server, run without a window."""
import json
import subprocess


class FigCraft:
    def __init__(self, read_roots, write_root):
        args = ["figcraft-cli", "mcp", "--headless"]
        for root in read_roots:
            args += ["--automation-read-root", str(root)]
        args += ["--automation-write-root", str(write_root)]
        self.p = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL, text=True)
        self.n = 0
        self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                "clientInfo": {"name": "design-script", "version": "1"}})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, message):
        self.p.stdin.write(json.dumps(message) + "\n")
        self.p.stdin.flush()

    def rpc(self, method, params):
        self.n += 1
        self.send({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params})
        while True:
            line = self.p.stdout.readline()
            if not line:
                raise RuntimeError("FigCraft closed the connection")
            reply = json.loads(line)
            if reply.get("id") == self.n:
                if "error" in reply:
                    raise RuntimeError(f"{method}: {reply['error']}")
                return reply["result"]

    def tool(self, name, **arguments):
        result = self.rpc("tools/call", {"name": name, "arguments": arguments})
        text = "".join(c.get("text", "") for c in result.get("content", []))
        if result.get("isError"):
            raise RuntimeError(f"{name}: {text[:900]}")
        return result.get("structuredContent") or (json.loads(text) if text[:1] in "{[" else text)

    def close(self):
        self.p.stdin.close()
        self.p.wait(timeout=20)
