## Default Permission

截图插件的默认权限：起一轮截图、覆盖层取页面数据、上报就绪、按坐标查光标下窗口、提交或取消。
覆盖层窗口（宿主里按窗口标签授权）需要这一组；宿主主窗口只需要 allow-start。

#### This default permission set includes the following:

- `allow-start`
- `allow-info`
- `allow-ready`
- `allow-window-at`
- `allow-commit`
- `allow-cancel`

## Permission Table

<table>
<tr>
<th>Identifier</th>
<th>Description</th>
</tr>


<tr>
<td>

`shot:allow-cancel`

</td>
<td>

Enables the cancel command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`shot:deny-cancel`

</td>
<td>

Denies the cancel command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`shot:allow-commit`

</td>
<td>

Enables the commit command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`shot:deny-commit`

</td>
<td>

Denies the commit command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`shot:allow-info`

</td>
<td>

Enables the info command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`shot:deny-info`

</td>
<td>

Denies the info command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`shot:allow-ready`

</td>
<td>

Enables the ready command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`shot:deny-ready`

</td>
<td>

Denies the ready command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`shot:allow-start`

</td>
<td>

Enables the start command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`shot:deny-start`

</td>
<td>

Denies the start command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`shot:allow-window-at`

</td>
<td>

Enables the window_at command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`shot:deny-window-at`

</td>
<td>

Denies the window_at command without any pre-configured scope.

</td>
</tr>
</table>
