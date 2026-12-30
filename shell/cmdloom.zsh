[[ -o interactive && -z ${_cmdloom_loaded-} ]] || return 0
autoload -Uz add-zsh-hook add-zle-hook-widget
zmodload zsh/datetime
zmodload zsh/mathfunc
typeset -g _cmdloom_loaded=1 _cmdloom_cmd='' _cmdloom_before='' _cmdloom_start=0
typeset -g _cmdloom_prefix='' _cmdloom_dir='' _cmdloom_offer='' _cmdloom_fd='' _cmdloom_pid=''
typeset -gx CMDLOOM_SESSION="$$-$EPOCHREALTIME-$RANDOM"
typeset -g _cmdloom_accept=${CMDLOOM_ACCEPT_KEY:-${_cmdloom_key:-Right}}
[[ $_cmdloom_accept == Right ]] && _cmdloom_accept='^[[C'

_cmdloom_preexec() {
  emulate -L zsh
  _cmdloom_cmd=$1
  _cmdloom_before=$PWD
  _cmdloom_start=$(( int(EPOCHREALTIME * 1000) ))
  [[ -z $1 || $1 == ' '* ]] && export CMDLOOM_SKIP=1
  return 0
}
_cmdloom_precmd() {
  local rc=$?
  emulate -L zsh
  unset CMDLOOM_SKIP
  if [[ -n $_cmdloom_cmd && $_cmdloom_cmd != ' '* && $_cmdloom_cmd != cmdloom\ * ]]; then
    local elapsed=$(( int(EPOCHREALTIME * 1000) - _cmdloom_start ))
    print -rn -- "$_cmdloom_cmd" | command cmdloom record --stdin --session "$CMDLOOM_SESSION" \
      --cwd "$_cmdloom_before" --cwd-after "$PWD" --exit-code "$rc" \
      --started-at "$_cmdloom_start" --duration-ms "$elapsed" 2>/dev/null
  fi
  _cmdloom_cmd=''
  return 0
}
_cmdloom_cancel() {
  if [[ -n $_cmdloom_fd ]]; then
    zle -F "$_cmdloom_fd" 2>/dev/null
    exec {_cmdloom_fd}<&-
    _cmdloom_fd=''
    [[ -n $_cmdloom_pid ]] && kill "$_cmdloom_pid" 2>/dev/null
    _cmdloom_pid=''
  fi
  _cmdloom_prefix='' _cmdloom_offer=''
  return 0
}
_cmdloom_ready() {
  emulate -L zsh
  [[ $1 == $_cmdloom_fd ]] || return 0
  local reply=''
  IFS= read -r -u "$1" reply
  zle -F "$1"
  exec {_cmdloom_fd}<&-
  _cmdloom_fd='' _cmdloom_pid=''
  if [[ $PWD == $_cmdloom_dir && $BUFFER == $_cmdloom_prefix && -z $RBUFFER &&
        $reply == "$BUFFER"?* && -z $POSTDISPLAY ]]; then
    _cmdloom_offer=$reply
    POSTDISPLAY=${reply#"$BUFFER"}
    region_highlight+=("P$#BUFFER $#reply fg=8 memo=cmdloom")
    zle -R
  fi
  return 0
}
_cmdloom_reset() {
  [[ -n $_cmdloom_offer ]] && POSTDISPLAY=''
  region_highlight=("${(@)region_highlight:#*memo=cmdloom}")
  _cmdloom_cancel
}
_cmdloom_refresh() {
  emulate -L zsh
  [[ $BUFFER == $_cmdloom_prefix && $PWD == $_cmdloom_dir && -z $RBUFFER ]] && return 0
  _cmdloom_reset
  [[ -n $BUFFER && -z $RBUFFER && -z $POSTDISPLAY && $BUFFER != ' '* && $BUFFER != *$'\n'* ]] || return 0
  _cmdloom_prefix=$BUFFER _cmdloom_dir=$PWD
  exec {_cmdloom_fd}< <(
    sleep "${CMDLOOM_DEBOUNCE:-0.08}" || exit
    print -rn -- "$_cmdloom_prefix" | command cmdloom suggest --inline --stdin 2>/dev/null
  )
  _cmdloom_pid=$!
  zle -Fw "$_cmdloom_fd" _cmdloom_ready
}
_cmdloom_feedback() {
  print -rn -- "$_cmdloom_offer" | command cmdloom feedback "$1" --stdin 2>/dev/null
}
_cmdloom_accept_widget() {
  if [[ -n $_cmdloom_offer && $BUFFER == $_cmdloom_prefix && $PWD == $_cmdloom_dir && -z $RBUFFER ]]; then
    _cmdloom_feedback accepted
    LBUFFER=$_cmdloom_offer
    _cmdloom_reset
  else
    zle .forward-char
  fi
}
_cmdloom_finish() {
  [[ -n $_cmdloom_offer ]] && _cmdloom_feedback rejected
  _cmdloom_reset
}
_cmdloom_list() {
  local choices
  choices=$(print -rn -- "$BUFFER" | command cmdloom suggest --stdin 2>/dev/null)
  zle -M "${choices:-No suggestions}"
}
add-zsh-hook preexec _cmdloom_preexec
add-zsh-hook precmd _cmdloom_precmd
add-zsh-hook chpwd _cmdloom_cancel
add-zle-hook-widget line-pre-redraw _cmdloom_refresh
add-zle-hook-widget line-finish _cmdloom_finish
zle -N _cmdloom_accept_widget
zle -N _cmdloom_list
zle -N _cmdloom_ready
bindkey "$_cmdloom_accept" _cmdloom_accept_widget
[[ $_cmdloom_accept == '^[[C' ]] && bindkey '^[OC' _cmdloom_accept_widget
bindkey "${CMDLOOM_LIST_KEY:-^G}" _cmdloom_list
