# Source in interactive Bash 5.1+ or Zsh to report the working directory.
__ztermy_osc7() {
    local rc=$? cwd=$PWD LC_ALL=C
    if [[ $cwd == *[[:cntrl:]]* ]]; then
        # Revoke the previous path without writing control bytes from this one.
        printf '\033]7;\033\\'
    else
        cwd=${cwd//\%/%25}
        cwd=${cwd// /%20}
        cwd=${cwd//\#/%23}
        cwd=${cwd//\?/%3F}
        printf '\033]7;file://%s\033\\' "$cwd"
    fi
    # A nonzero precmd result would skip subsequent Zsh hooks.
    if [[ -n ${BASH_VERSION-} ]]; then return "$rc"; fi
}

if [[ -n ${ZSH_VERSION-} ]]; then
    autoload -Uz add-zsh-hook
    add-zsh-hook precmd __ztermy_osc7
elif [[ ${PROMPT_COMMAND[*]-} != *__ztermy_osc7* ]]; then
    PROMPT_COMMAND+=(__ztermy_osc7)
fi
