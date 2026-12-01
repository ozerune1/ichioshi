/*
 * Ichioshi's Steam sign-in, passed to Steam's own Windows client (in its
 * Wine prefix on the phone): Steam keeps a remembered sign-in as its
 * refresh token, protected with Windows' data protection (CryptProtectData,
 * the account's name as its entropy), in %LOCALAPPDATA%\Steam\local.vdf
 * under ConnectCache, keyed by the CRC-32 of the account's name (in hex)
 * and "1". Wine's own data protection has to do it, so this runs in the
 * prefix, just before Steam.
 *
 *   steam-login.exe <in> <local.vdf>
 *     <in>: the account's name, its token and the key, a line each; deleted
 *     once read (it holds the token in plain text).
 *   steam-login.exe --check <local.vdf> <name>
 *     prints the token protected in it (tests only).
 */
#include <windows.h>
#include <wincrypt.h>
#include <stdio.h>
#include <string.h>

static int hexval(int c)
{
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

static int check(const char *path, const char *name)
{
    static char text[65536];
    static BYTE blob[32768];
    FILE *f = fopen(path, "rb");
    if (!f) return 3;
    size_t n = fread(text, 1, sizeof(text) - 1, f);
    fclose(f);
    text[n] = 0;
    /* The value after the key: the last quoted string of hex. */
    char *start = strstr(text, "ConnectCache");
    if (!start) return 4;
    start = strchr(start, '{');
    if (!start) return 4;
    char *q1 = strchr(start, '"'), *q2 = q1 ? strchr(q1 + 1, '"') : NULL;
    char *q3 = q2 ? strchr(q2 + 1, '"') : NULL, *q4 = q3 ? strchr(q3 + 1, '"') : NULL;
    if (!q4) return 4;
    DWORD len = 0;
    for (char *p = q3 + 1; p + 1 < q4 && len < sizeof(blob); p += 2)
    {
        int hi = hexval(p[0]), lo = hexval(p[1]);
        if (hi < 0 || lo < 0) return 5;
        blob[len++] = (BYTE)(hi << 4 | lo);
    }
    DATA_BLOB in = { len, blob }, ent = { (DWORD)strlen(name), (BYTE *)name }, out;
    if (!CryptUnprotectData(&in, NULL, &ent, NULL, NULL, 0, &out)) return 6;
    fwrite(out.pbData, 1, out.cbData, stdout);
    printf("\n");
    LocalFree(out.pbData);
    return 0;
}

int main(int argc, char **argv)
{
    if (argc == 4 && !strcmp(argv[1], "--check")) return check(argv[2], argv[3]);
    if (argc < 3) return 2;

    static char buf[16384];
    FILE *f = fopen(argv[1], "rb");
    if (!f) return 3;
    size_t n = fread(buf, 1, sizeof(buf) - 1, f);
    fclose(f);
    buf[n] = 0;
    char *name = strtok(buf, "\r\n");
    char *token = strtok(NULL, "\r\n");
    char *key = strtok(NULL, "\r\n");
    if (!name || !token || !key) return 4;

    DATA_BLOB in = { (DWORD)strlen(token), (BYTE *)token };
    DATA_BLOB ent = { (DWORD)strlen(name), (BYTE *)name };
    DATA_BLOB out;
    if (!CryptProtectData(&in, NULL, &ent, NULL, NULL, 0, &out)) return 5;

    FILE *o = fopen(argv[2], "wb");
    if (!o) return 6;
    fprintf(o, "\"MachineUserConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n"
               "\t\t\t\t\"ConnectCache\"\n\t\t\t\t{\n\t\t\t\t\t\"%s\"\t\t\"", key);
    for (DWORD i = 0; i < out.cbData; i++) fprintf(o, "%02x", out.pbData[i]);
    fprintf(o, "\"\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n");
    fclose(o);
    LocalFree(out.pbData);
    SecureZeroMemory(buf, sizeof(buf));
    DeleteFileA(argv[1]);
    return 0;
}
