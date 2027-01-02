# Corre las pruebas contra los servidores locales (tests/servers.py ya levantado). Uso: bash tests/probar.sh CARPETA
export LAPIFTP_TEST="$1"; L=$(dirname "$1"); cd "$(dirname "$0")/.."
T=$(ls -t target/debug/build/lapiftp/*/out/lapiftp-*.exe target/debug/deps/lapiftp-*.exe 2>/dev/null | head -1)
for t in ${SOLO:-ftp console_like ftpes ftps_implicit sftp active_mode pause resume_ftp resume_console resume_sftp by_name erase_ftp erase_console erase_ps5 erase_sftp measure_ftp measure_console measure_ps3 measure_sftp relay_ftp_sftp relay_sftp_console relay_consoles relay_tls relay_same no_mdtm console_self console_short}; do
  (timeout 45 "$T" --exact --nocapture --ignored "$([ $t = active_mode ] && echo app::live::active_mode_and_key || { [ $t = pause ] && echo app::live::pause_and_cancel || echo app::live::$t; })" > "$L/$t.log" 2>&1
  echo "== $t: $(grep -E '^test result' "$L/$t.log")"; grep -A3 panicked "$L/$t.log" | cut -c1-600 | head -6) &
done; wait
