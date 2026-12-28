"""Servidores de prueba locales: FTP (2121), FTP raro sin MLSD ni SIZE (2122), FTPS explícito (2123), FTPS implícito (2124), FTP que cuenta lo libre como webMAN (2126), FTP sin MDTM como una PS5 (2127 a 2130) y SFTP (2222).
Uso: python servers.py CARPETA   (usuario «lapi», contraseña «prueba»; necesita pyftpdlib, pyopenssl y paramiko)"""
import os, socket, sys, threading, time
import paramiko
from pyftpdlib.authorizers import DummyAuthorizer
from pyftpdlib.filesystems import AbstractedFS
from pyftpdlib.handlers import FTPHandler, TLS_FTPHandler
from pyftpdlib.servers import FTPServer
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import rsa
import datetime

root = os.path.abspath(sys.argv[1]); os.makedirs(root, exist_ok=True)
key = rsa.generate_private_key(65537, 2048)
name = x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME, "prueba")])
now = datetime.datetime.now(datetime.timezone.utc)
cert = x509.CertificateBuilder().subject_name(name).issuer_name(name).public_key(key.public_key()).serial_number(1).not_valid_before(now - datetime.timedelta(1)).not_valid_after(now + datetime.timedelta(30)).sign(key, hashes.SHA256())
pem = os.path.join(os.path.dirname(root), "prueba.pem")
with open(pem, "wb") as f:
    f.write(key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.TraditionalOpenSSL, serialization.NoEncryption()) + cert.public_bytes(serialization.Encoding.PEM))

class FS(AbstractedFS):
    # El original cambia la carpeta actual de todo el proceso y los puertos se molestan entre sí.
    def chdir(self, path): os.scandir(path).close(); self.cwd = self.fs2ftp(path)

last = []  # todos comparten un solo bucle; el modo con hilos de pyftpdlib pierde respuestas
def ftp(port, base, **attrs):
    home = os.path.join(root, str(port)); os.makedirs(home, exist_ok=True)
    auth = DummyAuthorizer(); auth.add_user("lapi", "prueba", home, perm="elradfmwMT"); auth.add_anonymous(home)
    h = type(f"H{port}", (base,), {"authorizer": auth, "abstracted_fs": FS, "banner": "Servidor de prueba", "permit_foreign_addresses": False, **attrs})
    last.append(FTPServer(("127.0.0.1", port), h))

# El 2121 informa el espacio libre con AVBL.
class Avbl(FTPHandler):
    proto_cmds = {**FTPHandler.proto_cmds, "AVBL": dict(perm="l", auth=True, arg=None, help="AVBL")}
    def __init__(self, *a, **k): super().__init__(*a, **k); self._extra_feats = [*self._extra_feats, "AVBL"]
    def ftp_AVBL(self, line): self.respond("213 123456789")
    # Lo que está en «usb» es otro disco: como en una consola, no se puede mover ahí sin copiar.
    def ftp_RNTO(self, path):
        if "usb" in path.replace(os.sep, "/").split("/"): self._rnfr = None; return self.respond("550 Cross-device link.")
        return super().ftp_RNTO(path)
ftp(2121, Avbl)
class Webman(FTPHandler):
    def respond(self, resp, *a, **k): super().respond("226 [/dev_hdd0] [ 120.5 GB free CPU: 60C]" if resp.startswith("226 Transfer") else resp, *a, **k)
ftp(2126, Webman)
# Como una consola: sin FEAT, MLSD, SIZE, MDTM ni EPSV, y anuncia una IP equivocada en PASV.
few = {k: v for k, v in FTPHandler.proto_cmds.items() if k not in ("FEAT", "MLSD", "MLST", "SIZE", "MDTM", "EPSV", "OPTS", "MFMT")}
ftp(2122, FTPHandler, proto_cmds=few, masquerade_address="10.99.99.99")
# Como el FTP de una PS5: tiene SIZE pero no MDTM, y contesta 502 a lo que no conoce.
class Ps5(FTPHandler):
    def respond(self, resp, *a, **k): super().respond("502 Command not recognized" if resp.startswith("500 ") else resp, *a, **k)
# También descifra al vuelo los ejecutables firmados (SELF): informa el tamaño del programa descifrado y «SELF» lo prende o apaga.
def unpacked(path):
    with open(path, "rb") as f: b = f.read(4096)
    if b[:4] not in (b"\x54\x14\xf5\xee", b"\x4f\x15\x3d\x1d"): return None
    e = 32 + 32 * int.from_bytes(b[24:26], "little"); p = e + int.from_bytes(b[e+32:e+40], "little"); u = lambda i: int.from_bytes(b[i:i+8], "little")
    return max(u(p + 56*i + 8) + u(p + 56*i + 32) for i in range(b[e+56]))
class Ps5Fs(FS):
    def getsize(self, path): return (self.cmd_channel.elf and unpacked(path)) or super().getsize(path)
    def format_list(self, basedir, listing, ignore_err=True):
        for line in super().format_list(basedir, listing, ignore_err):
            w = line.decode().rstrip().split(None, 8); full = os.path.join(basedir, w[8])
            if os.path.isfile(full): w[4] = str(self.getsize(full))
            yield (" ".join(w) + "\r\n").encode()
class Ps5Self(Ps5):
    elf = True
    def ftp_SELF(self, line): self.elf = not self.elf; self.respond(f"200 SELF transfer mode {'enabled' if self.elf else 'disabled'}")
class Ps5Raw(Ps5Self): elf = False
class Ps5Short(Ps5Self):
    """Dice «listo» pero guarda el archivo cortado."""
    def on_file_received(self, file): os.truncate(file, 150_000)
ps5 = {k: v for k, v in FTPHandler.proto_cmds.items() if k not in ("FEAT", "MLSD", "MLST", "MDTM", "EPSV", "OPTS", "MFMT", "NOOP")}
own = {**ps5, "SELF": dict(perm=None, auth=True, arg=False, help="SELF")}
ftp(2127, Ps5Self, proto_cmds=own, abstracted_fs=Ps5Fs)
ftp(2128, Ps5Self, proto_cmds=ps5, abstracted_fs=Ps5Fs)
ftp(2129, Ps5Raw, proto_cmds=own, abstracted_fs=Ps5Fs)
ftp(2130, Ps5Short, proto_cmds=own, abstracted_fs=Ps5Fs)
ftp(2123, TLS_FTPHandler, certfile=pem, tls_control_required=True, tls_data_required=True)
# TLS implícito: un túnel delante de un FTP común.
import asyncio, ssl
ftp(2125, FTPHandler)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); ctx.load_cert_chain(pem)
async def relay(r, w):
    r2, w2 = await asyncio.open_connection("127.0.0.1", 2125)
    async def pump(a, b):
        try:
            while d := await a.read(4096): b.write(d); await b.drain()
        except OSError: pass
        b.close()
    await asyncio.gather(pump(r, w2), pump(r2, w))
def tunnel():
    async def go():
        async with await asyncio.start_server(relay, "127.0.0.1", 2124, ssl=ctx) as srv: await srv.serve_forever()
    asyncio.run(go())
threading.Thread(target=tunnel, daemon=True).start()

home = os.path.join(root, "2222"); os.makedirs(home, exist_ok=True)
class Files(paramiko.SFTPServerInterface):
    def p(self, path): return home + self.canonicalize(path).replace("/", os.sep)
    def canonicalize(self, path): return os.path.normpath("/" + path).replace("\\", "/").replace("//", "/")
    def guard(self, f):
        try: return f()
        except OSError as e: return paramiko.SFTPServer.convert_errno(e.errno)
    def list_folder(self, path):
        def go():
            out = []
            for n in os.listdir(self.p(path)):
                a = paramiko.SFTPAttributes.from_stat(os.stat(os.path.join(self.p(path), n))); a.filename = n; out.append(a)
            return out
        return self.guard(go)
    def stat(self, path): return self.guard(lambda: paramiko.SFTPAttributes.from_stat(os.stat(self.p(path))))
    lstat = stat
    def open(self, path, flags, attr):
        def go():
            fd = os.open(self.p(path), flags | os.O_BINARY, 0o666)
            mode = "r+b" if flags & os.O_RDWR else ("wb" if flags & os.O_WRONLY else "rb")
            f = os.fdopen(fd, mode if mode != "wb" else "wb"); h = paramiko.SFTPHandle(flags); h.readfile = f; h.writefile = f; return h
        return self.guard(go)
    def ok(self, f):
        r = self.guard(f); return paramiko.SFTP_OK if r is None else r
    def remove(self, p): return self.ok(lambda: os.remove(self.p(p)))
    def rename(self, a, b): return self.ok(lambda: os.rename(self.p(a), self.p(b)))
    def mkdir(self, p, a): return self.ok(lambda: os.mkdir(self.p(p)))
    def rmdir(self, p): return self.ok(lambda: os.rmdir(self.p(p)))
    def chattr(self, p, a): return self.ok(lambda: os.utime(self.p(p), (a.st_atime, a.st_mtime)) if a.st_mtime else None)
class Sftp(paramiko.SFTPServer):
    """Suma el espacio del disco, como OpenSSH."""
    def _send_server_version(self):
        self._read_packet()
        m = paramiko.Message(); m.add_int(3); m.add_string("statvfs@openssh.com"); m.add_string("2")
        self._send_packet(2, m); return 3
    def _process(self, t, n, msg):
        if t != 200: return super()._process(t, n, msg)
        if msg.get_text() != "statvfs@openssh.com": return self._send_status(n, paramiko.SFTP_OP_UNSUPPORTED)
        m = paramiko.Message(); m.add_int(n)
        for v in (4096, 4096, 1000, 300, 250, 10, 5, 5, 1, 0, 255): m.add_int64(v)
        self._send_packet(201, m)
class Auth(paramiko.ServerInterface):
    def check_channel_request(self, kind, i): return paramiko.OPEN_SUCCEEDED
    def get_allowed_auths(self, u): return "password,publickey"
    def check_auth_password(self, u, p): return paramiko.AUTH_SUCCESSFUL if (u, p) == ("lapi", "prueba") else paramiko.AUTH_FAILED
    def check_auth_publickey(self, u, k): return paramiko.AUTH_SUCCESSFUL if u == "lapi" and k.get_base64() == user_key.get_base64() else paramiko.AUTH_FAILED
host = paramiko.RSAKey.generate(2048)
raw = rsa.generate_private_key(65537, 2048)
clave = os.path.join(os.path.dirname(root), "clave")
with open(clave, "wb") as f: f.write(raw.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.OpenSSH, serialization.BestAvailableEncryption(b"frase")))
user_key = paramiko.RSAKey.from_private_key_file(clave, password="frase")
s = socket.socket(); s.bind(("127.0.0.1", 2222)); s.listen(50)
def serve():
    while True:
        c, _ = s.accept()
        def go(c=c):
            try:
                t = paramiko.Transport(c); t.add_server_key(host); t.set_subsystem_handler("sftp", Sftp, Files); t.start_server(server=Auth())
            except Exception as e: print("ssh", e)
        threading.Thread(target=go, daemon=True).start()
threading.Thread(target=serve, daemon=True).start()
print("listo", flush=True)
last[-1].serve_forever()
