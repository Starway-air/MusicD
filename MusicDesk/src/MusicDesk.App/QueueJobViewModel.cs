using System.ComponentModel;
using System.Runtime.CompilerServices;

namespace MusicDesk.App;

public sealed class QueueJobViewModel : INotifyPropertyChanged
{
    private string _status = "等待中";
    private string _message = "等待解析音质";
    private double _progress;
    private bool _isIndeterminate = true;
    private bool _canCancel = true;
    private bool _canRetry;

    public Guid Id { get; } = Guid.NewGuid();
    public string Title { get; init; } = "";
    public string Details { get; init; } = "";
    public string Status { get => _status; set => Set(ref _status, value); }
    public string Message { get => _message; set => Set(ref _message, value); }
    public double Progress { get => _progress; set => Set(ref _progress, value); }
    public bool IsIndeterminate { get => _isIndeterminate; set => Set(ref _isIndeterminate, value); }
    public bool CanCancel { get => _canCancel; set => Set(ref _canCancel, value); }
    public bool CanRetry { get => _canRetry; set => Set(ref _canRetry, value); }

    public event PropertyChangedEventHandler? PropertyChanged;

    private void Set<T>(ref T field, T value, [CallerMemberName] string? propertyName = null)
    {
        if (EqualityComparer<T>.Default.Equals(field, value)) return;
        field = value;
        PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(propertyName));
    }
}
