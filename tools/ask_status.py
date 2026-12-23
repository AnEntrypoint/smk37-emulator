import json
import socket
import sys

asker = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
asker.settimeout(1)
for attempt in range(20):
    try:
        asker.sendto(b"status", ("127.0.0.1", int(sys.argv[1])))
        print(json.dumps(json.loads(asker.recv(65535)), indent=1))
        break
    except (OSError, ValueError):
        continue
else:
    sys.exit("the MC-420 does not answer")
