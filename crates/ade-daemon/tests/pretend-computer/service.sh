# Starts and ends the pretend service. Its id is in a file.
PID=$PRETEND_HOME/.pretend-service
end_service() {
  [ -f "$PID" ] || return 0
  pid=$(cat "$PID")
  kill "$pid" 2>/dev/null
  while kill -0 "$pid" 2>/dev/null; do sleep 0.05; done
  rm -f "$PID"
}
# The PATH of the service, and its command. It gets nothing else from here.
start_service() {
  path=$1
  shift
  env -i HOME="$PRETEND_HOME" PATH="$path" "$@" </dev/null >"$PRETEND_HOME/.pretend-log" 2>&1 &
  echo $! >"$PID"
}
