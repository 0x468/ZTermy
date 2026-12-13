# Source in interactive Bash 5.1+ to report this shell's directory over OSC 7.
__ztermy_osc7() {
    local status=$? path=$PWD LC_ALL=C
    if [[ $path == *[[:cntrl:]]* ]]; then
        # Revoke the previous path without writing control bytes from this one.
        printf '\033]7;\033\\'
    else
        path=${path//%/%25}
        path=${path// /%20}
        path=${path//\#/%23}
        path=${path//\?/%3F}
        printf '\033]7;file://%s\033\\' "$path"
    fi
    return "$status"
}

if [[ ${PROMPT_COMMAND[*]-} != *__ztermy_osc7* ]]; then
    PROMPT_COMMAND+=(__ztermy_osc7)
fi
