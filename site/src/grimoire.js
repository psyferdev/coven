// On a phone the chapter list starts folded, so the page itself comes first.
if (matchMedia("(max-width: 860px)").matches) document.querySelector(".chapters").open = false;
