"""Development helper: answers Minecraft status pings on localhost so the launcher's
server status (online, players, MOTD) can be tried without a real server.

    python -I dev/fake_status.py            # Java on 127.0.0.1:25599, Bedrock on 127.0.0.1:19199

Pair it with dev/distribution.json, whose "도트 로컬" servers point at these ports.
"""

import json
import socket
import struct
import threading
import time

MAGIC = bytes.fromhex("00ffff00fefefefefdfdfdfd12345678")


def varint(value: int) -> bytes:
    value &= 0xFFFFFFFF
    out = b""
    while True:
        byte = value & 0x7F
        value >>= 7
        if value:
            out += bytes([byte | 0x80])
        else:
            return out + bytes([byte])


def read_varint(sock: socket.socket) -> int:
    result = 0
    for i in range(5):
        b = sock.recv(1)
        if not b:
            raise ConnectionError
        result |= (b[0] & 0x7F) << (7 * i)
        if not b[0] & 0x80:
            return result
    raise ValueError("varint too long")


def java(port: int) -> None:
    server = socket.socket()
    server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    server.bind(("127.0.0.1", port))
    server.listen()
    while True:
        conn, _ = server.accept()
        try:
            for _ in range(2):  # handshake, status request
                length = read_varint(conn)
                conn.recv(length)
            status = {
                "version": {"name": "1.21.1", "protocol": 767},
                "players": {"max": 50, "online": 12 + int(time.time()) % 5},
                "description": {"text": "§a도트 로컬 야생", "extra": [{"text": "\n§7이번 주말 건축 대회 진행 중!"}]},
            }
            data = json.dumps(status, ensure_ascii=False).encode()
            payload = b"\x00" + varint(len(data)) + data
            conn.sendall(varint(len(payload)) + payload)
        except Exception:
            pass
        finally:
            conn.close()


def bedrock(port: int) -> None:
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.bind(("127.0.0.1", port))
    while True:
        data, addr = sock.recvfrom(2048)
        if not data or data[0] != 0x01:
            continue
        text = "MCPE;§b도트 로컬 마을;800;1.26.66;4;30;1234;리소스팩 자동 적용;Survival;1;19199;19200;".encode()
        pong = b"\x1c" + data[1:9] + struct.pack(">q", 7) + MAGIC + struct.pack(">H", len(text)) + text
        sock.sendto(pong, addr)


if __name__ == "__main__":
    threading.Thread(target=java, args=(25599,), daemon=True).start()
    threading.Thread(target=bedrock, args=(19199,), daemon=True).start()
    print("fake status: java 127.0.0.1:25599, bedrock 127.0.0.1:19199 (Ctrl+C to stop)")
    while True:
        time.sleep(3600)
